//! A simulated network read as a collection run, from its replies with no
//! sidecar and no device: each device's rows as the run stores them, with
//! the command line, its log line and the time behind each, and why each
//! table a device holds no row of is empty. Shared by the tests here.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::textfsm::Engine;
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::reply::device_run_from_replies;
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, rows_for_step, rows_of};
use corelens_intent::{AtKind, Coverage, Run, RunSource};
use corelens_sim::network::slug;
use corelens_sim::platform::Platform;
use corelens_sim::Network;
use corelens_topology::{DeviceIn, Row};

/// When a network's first device answered; each next one a second later.
pub const RAN_AT: i64 = 1_767_225_600_000;

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn network(name: &str) -> Network {
    Network::load(repo().join("crates/corelens-sim/networks").join(name)).unwrap()
}

pub fn with_scenario(net: &Network, name: &str) -> Network {
    net.with(&net.scenario(name).unwrap()).unwrap()
}

fn catalog_of(platform: Platform) -> &'static str {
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
        Platform::Esxi => "esxi",
        Platform::Linux => "hosts",
        Platform::Windows => "windows",
    }
}

/// A row's hash as the run would keep it: any twelve hex digits that
/// change with the row do for these tests.
fn h12(n: &impl std::fmt::Debug) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{n:?}").hash(&mut h);
    format!("{:012x}", h.finish() & 0xffff_ffff_ffff)
}

/// The network as a collection run `id` reads it.
pub fn collect(net: &Network, id: &str) -> Run {
    let catalogs: Vec<Catalog> = load_dir(&repo().join("resources/catalog")).unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..RunOptions::default()
    };
    let mut devices = Vec::new();
    let mut coverage = BTreeMap::new();
    for (i, d) in net.devices.iter().enumerate() {
        let at = RAN_AT + i as i64 * 1000;
        let catalog = catalogs
            .iter()
            .find(|c| c.os == catalog_of(d.spec.platform))
            .unwrap();
        // A collector enables first where the login is not privileged.
        let prompt = format!("{}#", d.spec.name);
        let run = device_run_from_replies(
            catalog,
            &d.spec.address,
            &prompt,
            |cmd: &str| d.replies.get(&slug(cmd)).cloned(),
            &options,
            at as u64,
        );
        let mut stored = Vec::new();
        // The log line of each answer, from 1 as the command log numbers them.
        for (seq, r) in run
            .results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.outcome.status == "ok")
        {
            stored.extend(
                rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome))
                    .into_iter()
                    .map(|n| ((r.step.id.clone(), r.step.cmd.clone(), seq as i64 + 1), n)),
            );
        }
        across_commands(&mut stored, |s| s.0.as_str());
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for ((step, cmd, seq), n) in stored {
            let h = h12(&(&n.columns, &n.extra));
            let mut columns = n.columns;
            columns.insert("_cmd".into(), cmd);
            let mut extra = n.extra;
            extra.insert("_seq".into(), seq.into());
            extra.insert("_h".into(), h.into());
            tables.entry(n.table).or_default().push(Row {
                command: step,
                columns,
                extra,
                at: Some(at),
            });
        }
        let device_id = format!("dev-{}", d.spec.name.to_ascii_lowercase());
        // Why each table the platform can fill holds nothing here.
        let feeds: Vec<String> = catalog
            .commands
            .iter()
            .flat_map(|c| c.feeds.iter().cloned())
            .collect();
        for table in feeds {
            if tables.contains_key(&table)
                || coverage.contains_key(&(device_id.clone(), table.clone()))
            {
                continue;
            }
            let feeding: Vec<_> = run
                .results
                .iter()
                .filter(|r| r.step.feeds.contains(&table))
                .collect();
            let state = if let Some(r) = feeding.iter().find(|r| r.outcome.status == "ok") {
                Coverage::RanEmpty {
                    command: r.step.cmd.clone(),
                    at: Some(at),
                    at_kind: AtKind::Reply,
                }
            } else if let Some(r) = feeding.iter().find(|r| {
                matches!(
                    r.outcome.status.as_str(),
                    "skipped" | "refused" | "unsupported"
                )
            }) {
                Coverage::NotRun {
                    command: Some(r.step.cmd.clone()),
                    status: r.outcome.status.clone(),
                    reason: r.outcome.error.clone(),
                }
            } else if let Some(r) = feeding.first() {
                Coverage::Failed {
                    command: r.step.cmd.clone(),
                    status: r.outcome.status.clone(),
                    error: r.outcome.error.clone(),
                }
            } else {
                Coverage::NotPlanned
            };
            coverage.insert((device_id.clone(), table), state);
        }
        devices.push(DeviceIn {
            device_id,
            host: d.spec.address.clone(),
            os: run.os.clone(),
            role: run.role.clone(),
            prompt: run.prompt.clone(),
            version_text: run.version_text.clone(),
            tables,
        });
    }
    Run {
        id: id.to_string(),
        source: RunSource::Live,
        started_ms: RAN_AT,
        devices,
        coverage,
    }
}
