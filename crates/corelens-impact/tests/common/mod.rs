//! The simulated campus read as a collection run, from its replies with no
//! sidecar and no device: shared by the tests in this folder.

#![allow(dead_code, clippy::new_without_default)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::textfsm::Engine;
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::reply::device_run_from_replies;
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, rows_for_step, rows_of};
use corelens_impact::*;
use corelens_sim::network::slug;
use corelens_sim::Network;
use corelens_topology::diff::{fact_diff, FactChange};
use corelens_topology::{DeviceIn, Row};

/// When the campus's first device answered; each next one a second later.
pub const RAN_AT: i64 = 1_767_225_600_000;

/// When `device`'s replies came.
pub fn ran_at(campus: &Campus, device: &str) -> i64 {
    RAN_AT
        + campus
            .net
            .devices
            .iter()
            .position(|d| d.spec.name == device)
            .unwrap() as i64
            * 1000
}

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub struct Campus {
    pub net: Network,
    pub catalog: Catalog,
    pub options: RunOptions,
    /// Every shipped catalog, for a network with more than Cisco IOS in it.
    pub catalogs: Vec<Catalog>,
}

impl Campus {
    pub fn new() -> Campus {
        let net = Network::load(repo().join("crates/corelens-sim/networks/campus")).unwrap();
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        let catalog = catalogs
            .iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap()
            .clone();
        let options = RunOptions {
            engine: Some(Arc::new(Engine::new(
                repo().join("resources/templates/ntc"),
            ))),
            ..RunOptions::default()
        };
        Campus {
            net,
            catalog,
            options,
            catalogs,
        }
    }

    /// Another of the simulated networks, read the same way.
    pub fn network(name: &str) -> Campus {
        let mut c = Campus::new();
        c.net = Network::load(repo().join("crates/corelens-sim/networks").join(name)).unwrap();
        c
    }

    /// The catalog a device of the network is collected with.
    fn catalog_of(&self, platform: corelens_sim::platform::Platform) -> &Catalog {
        use corelens_sim::platform::Platform;
        let os = match platform {
            Platform::CiscoIos => return &self.catalog,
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
        };
        self.catalogs.iter().find(|c| c.os == os).unwrap()
    }

    /// The network as a collection run reads it: every device's rows, cited
    /// by the command sent and the time its reply came, and the links the
    /// topology builder finds in them.
    pub fn run(&self, net: &Network) -> Run {
        self.read(net).0
    }

    /// The run, and the devices as the topology and path builders take them.
    pub fn read(&self, net: &Network) -> (Run, Vec<DeviceIn>) {
        let mut devices = Vec::new();
        let mut inputs = Vec::new();
        for (i, d) in net.devices.iter().enumerate() {
            let catalog = self.catalog_of(d.spec.platform);
            let feeds: BTreeSet<String> = catalog
                .commands
                .iter()
                .flat_map(|c| c.feeds.iter().cloned())
                .collect();
            let at = RAN_AT + i as i64 * 1000;
            let reply = |cmd: &str| d.replies.get(&slug(cmd)).cloned();
            let run = device_run_from_replies(
                catalog,
                &d.spec.address,
                &format!("{}#", d.spec.name),
                reply,
                &self.options,
                at as u64,
            );
            let mut stored = Vec::new();
            for r in run.results.iter().filter(|r| r.outcome.status == "ok") {
                let cite = Cite {
                    device: d.spec.name.clone(),
                    command: r.step.cmd.clone(),
                    ran_at: r.outcome.finished_ms as i64,
                };
                stored.extend(
                    rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome))
                        .into_iter()
                        .map(|n| ((r.step.id.clone(), cite.clone()), n)),
                );
            }
            across_commands(&mut stored, |s| s.0.as_str());
            let mut tables: BTreeMap<String, Vec<CitedRow>> = BTreeMap::new();
            for ((step, cite), n) in stored {
                tables.entry(n.table).or_default().push(CitedRow {
                    row: Row {
                        command: step,
                        columns: n.columns,
                        extra: n.extra,
                        at: None,
                    },
                    cite,
                });
            }
            inputs.push(DeviceIn {
                device_id: d.spec.name.clone(),
                host: d.spec.address.clone(),
                os: run.os.clone(),
                role: run.role.clone(),
                prompt: run.prompt.clone(),
                version_text: run.version_text.clone(),
                tables: tables
                    .iter()
                    .map(|(t, rows)| (t.clone(), rows.iter().map(|r| r.row.clone()).collect()))
                    .collect(),
            });
            devices.push(DeviceRows {
                name: d.spec.name.clone(),
                os: run.os.clone(),
                feeds: feeds.clone(),
                incomplete: Default::default(),
                tables,
            });
        }
        let graph = corelens_topology::build(&inputs);
        let name = |id: &str| {
            graph
                .node(id)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| id.to_string())
        };
        let kind = |k: corelens_topology::LinkKind| {
            serde_json::to_value(k)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default()
        };
        let links = graph
            .links
            .iter()
            .map(|l| Cable {
                a_dev: name(&l.a.node),
                a_if: l.a.port.clone(),
                b_dev: name(&l.b.node),
                b_if: l.b.port.clone(),
                kind: kind(l.kind),
            })
            .collect();
        (
            Run {
                id: "campus".into(),
                devices,
                links,
            },
            inputs,
        )
    }

    /// Every fact that moved between the campus and the campus under `scenario`.
    pub fn moved(&self, scenario: &str) -> Vec<FactChange> {
        let before = self.run(&self.net);
        let after = self.run(
            &self
                .net
                .with(&self.net.scenario(scenario).unwrap())
                .unwrap(),
        );
        let mut out = Vec::new();
        for b in &before.devices {
            let a = after.device(&b.name).unwrap();
            let names: BTreeSet<&String> = b.tables.keys().chain(a.tables.keys()).collect();
            for table in names {
                let rows = |d: &DeviceRows| {
                    d.rows(table)
                        .iter()
                        .map(|r| r.row.clone())
                        .collect::<Vec<_>>()
                };
                out.extend(fact_diff(&b.name, table, &rows(b), &rows(a)));
            }
        }
        assert!(!out.is_empty(), "{scenario} moves nothing");
        out
    }
}
