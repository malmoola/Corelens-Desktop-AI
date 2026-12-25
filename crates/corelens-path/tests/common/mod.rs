//! A simulated network read as a collection run, from its replies with no
//! session and no device, as the path builder takes it: shared by the tests
//! in this folder that trace over the simulator's networks.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::textfsm::Engine;
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::reply::device_run_from_replies;
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, rows_for_step, rows_of};
use corelens_sim::platform::Platform;
use corelens_sim::Network;
use corelens_topology::{DeviceIn, Row};

/// When the first device's replies came; each next one's a second later.
pub const RAN_AT: u64 = 1_767_225_600_000;

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The catalog a simulated device of this platform is collected with.
fn catalog_os(platform: Platform) -> &'static str {
    match platform {
        Platform::CiscoIos => "cisco_ios",
        Platform::CiscoNxos => "cisco_nxos",
        Platform::CiscoAsa | Platform::CiscoFtd => "cisco_asa",
        Platform::Fortios => "fortios",
        Platform::Panos => "panos",
        Platform::AristaEos => "arista_eos",
        Platform::Junos => "juniper_junos",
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
        Platform::Linux => "hosts",
    }
}

/// One of the simulator's networks, by its folder's name.
pub fn network(name: &str) -> Network {
    Network::load(repo().join("crates/corelens-sim/networks").join(name)).unwrap()
}

/// What a device answers: the recorded reply, or, to a command that only
/// picks lines out of another's reply (`show running-config | include
/// ^route |^crypto map`), those lines. A capability probe asks that way, and
/// what it finds decides what else is collected.
fn answered(d: &corelens_sim::network::Device, cmd: &str) -> Option<String> {
    if let Some(r) = d.reply_to(cmd) {
        return Some(r.clone());
    }
    let (of, wanted) = cmd.split_once(" | include ")?;
    let wanted: Vec<&str> = wanted.split('|').collect();
    let reply = d.reply_to(of)?;
    let picked: Vec<&str> = reply
        .lines()
        .filter(|l| {
            wanted.iter().any(|w| match w.strip_prefix('^') {
                Some(start) => l.starts_with(start),
                None => l.contains(w),
            })
        })
        .collect();
    Some(picked.join("\n"))
}

/// Every device of the network as the topology and path builders take it:
/// the rows a collection of it stores, each under the step it came from.
pub fn collected(net: &Network) -> Vec<DeviceIn> {
    let catalogs: Vec<Catalog> = load_dir(&repo().join("resources/catalog")).unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..RunOptions::default()
    };
    let mut inputs = Vec::new();
    for (i, d) in net.devices.iter().enumerate() {
        let os = catalog_os(d.spec.platform);
        let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
        let reply = |cmd: &str| answered(d, cmd);
        let run = device_run_from_replies(
            catalog,
            &d.spec.address,
            &format!("{}#", d.spec.name),
            reply,
            &options,
            RAN_AT + i as u64 * 1000,
        );
        let mut stored = Vec::new();
        for r in run.results.iter().filter(|r| r.outcome.status == "ok") {
            stored.extend(
                rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome))
                    .into_iter()
                    .map(|n| (r.step.id.clone(), n)),
            );
        }
        across_commands(&mut stored, |s| s.as_str());
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for (step, n) in stored {
            tables.entry(n.table).or_default().push(Row {
                command: step,
                columns: n.columns,
                extra: n.extra,
                at: None,
            });
        }
        inputs.push(DeviceIn {
            device_id: d.spec.name.clone(),
            host: d.spec.address.clone(),
            os: run.os.clone(),
            role: run.role.clone(),
            prompt: run.prompt.clone(),
            version_text: run.version_text.clone(),
            tables,
        });
    }
    inputs
}
