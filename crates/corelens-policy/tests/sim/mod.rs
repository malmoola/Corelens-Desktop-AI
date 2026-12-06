//! A simulated network read as a collection run stores it: each command
//! the catalog would send over SSH, its reply read by the catalog's parser
//! and the table normaliser, every row with the command as sent (`_cmd`),
//! its line in the command log (`_seq`) and when the reply arrived.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::load_dir;
use corelens_catalog::textfsm::{also_from_index, Engine};
use corelens_collect::tables::{rows_from_json, rows_from_xml};
use corelens_sim::network::slug;
use corelens_sim::Network;
use corelens_topology::{DeviceIn, Row};
use serde_json::Value;

/// When the first device answered; each next one a second later.
const RAN_AT: i64 = 1_767_225_600_000;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalog_of(platform: corelens_sim::platform::Platform) -> &'static str {
    use corelens_sim::platform::Platform::*;
    match platform {
        CiscoIos => "cisco_ios",
        CiscoNxos => "cisco_nxos",
        CiscoAsa | CiscoFtd => "cisco_asa",
        Fortios => "fortios",
        Panos => "panos",
        AristaEos => "arista_eos",
        Junos => "juniper_junos",
        Aoscx => "aoscx",
        Aoss => "aoss",
        CiscoIosxr => "cisco_iosxr",
        CiscoS300 => "cisco_s300",
        CiscoViptela => "cisco_viptela",
        CiscoWlcAireos => "cisco_wlc_aireos",
        HpeComware => "hpe_comware",
        Fortiswitch => "fortiswitch",
        ArubaOs => "aruba_os",
        ExtremeExos => "extreme_exos",
        RuckusIcx => "ruckus_icx",
        HuaweiVrp => "huawei_vrp",
        MikrotikRouteros => "mikrotik_routeros",
        UbiquitiEdgeos => "ubiquiti_edgeos",
        Vyos => "vyos",
        Cumulus => "cumulus",
        CumulusNvue => "cumulus_nvue",
        Sonic => "sonic",
        Onyx => "onyx",
        DellOs10 => "dell_os10",
        Esxi => "esxi",
        Linux => "hosts",
        Windows => "windows",
    }
}

pub fn collected(network: &str) -> Vec<DeviceIn> {
    let net = Network::load(repo().join("crates/corelens-sim/networks").join(network)).unwrap();
    let ntc = repo().join("resources/templates/ntc");
    let engine = Engine::new(&ntc);
    let also = also_from_index(&ntc).unwrap_or_default();
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    net.devices
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let os = catalog_of(d.spec.platform);
            let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
            let at = RAN_AT + i as i64 * 1000;
            let mut stored = Vec::new();
            let mut seq = 0i64;
            // Over SSH with no API login: an API command with a CLI reading
            // is asked and read as the plan would.
            for c in catalog.commands.iter().filter(|c| !c.cmd.contains('{')) {
                let parser = c.ssh_parser().to_string();
                let sent = corelens_catalog::plan::send_as(catalog, &parser, c.cmd.clone());
                let Some(raw) = d.replies.get(&slug(&sent)) else {
                    continue;
                };
                let rows: Vec<Value> = if let Some(t) = parser.strip_prefix("textfsm:") {
                    let a = also.get(t).cloned().unwrap_or_default();
                    match engine.parse(t, &a, raw) {
                        Ok(r) => r.into_iter().map(Value::Object).collect(),
                        Err(_) => continue,
                    }
                } else if let Some(r) = parser.strip_prefix("reader:") {
                    match corelens_collect::readers::read(r, raw) {
                        Ok(r) => r,
                        Err(_) => continue,
                    }
                } else if parser == "json" {
                    rows_from_json(&serde_json::from_str(raw).unwrap())
                } else if parser == "xml" {
                    rows_from_xml(raw).unwrap_or_default()
                } else {
                    continue;
                };
                seq += 1;
                let step = corelens_catalog::Step {
                    id: c.id.clone(),
                    cmd: sent.clone(),
                    gate: c.gate.clone(),
                    because: vec![],
                    parser,
                    feeds: c.feeds.clone(),
                    weight: c.weight(),
                    timeout: c.timeout(),
                    verified: c.verified,
                    context: None,
                    scope: None,
                };
                stored.extend(
                    corelens_collect::tables::rows_for_step(&step, &rows)
                        .into_iter()
                        .map(|n| ((step.id.clone(), sent.clone(), seq), n)),
                );
            }
            corelens_collect::tables::across_commands(&mut stored, |s: &(String, String, i64)| {
                s.0.as_str()
            });
            let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
            for ((step, cmd, seq), n) in stored {
                let mut columns = n.columns;
                columns.insert("_cmd".into(), cmd);
                let mut extra = n.extra;
                extra.insert("_seq".into(), seq.into());
                tables.entry(n.table).or_default().push(Row {
                    command: step,
                    columns,
                    extra,
                    at: Some(at),
                });
            }
            DeviceIn {
                device_id: d.spec.name.to_ascii_lowercase(),
                host: d.spec.address.clone(),
                os: Some(os.into()),
                role: None,
                prompt: format!("{}#", d.spec.name),
                version_text: String::new(),
                tables,
            }
        })
        .collect()
}

pub fn device<'a>(devices: &'a [DeviceIn], id: &str) -> &'a DeviceIn {
    devices
        .iter()
        .find(|d| d.device_id == id)
        .unwrap_or_else(|| panic!("no {id}"))
}
