//! One device's CDP and LLDP neighbours, for the page to list and draw.
//!
//! Two readings, in one shape. `device_neighbours` is what the open
//! project's newest collection run holds for the device: nothing is asked
//! of anything. `device_neighbours_live` logs in to the one address given
//! with the device's saved login, identifies it as a collection does, and
//! sends only its catalog's CDP and LLDP neighbour commands. No neighbour
//! is contacted, and nothing is kept but what is returned.
//!
//! Both readings go through the topology builder and the view a
//! collection's review reads, so a neighbour listed here is the neighbour
//! that review would draw: the same name, class, address and ports. Only
//! what CDP or LLDP reported is listed: a link the builder worked out from
//! a forwarding table, spanning tree or a shared subnet is not something
//! the device heard a neighbour say.

use std::collections::BTreeMap;

use corelens_catalog::Step;
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::session::{CollectorSession, StartSession};
use corelens_discover::crawl::ReachedBy;
use corelens_discover::etherchannel::PortChannel;
use corelens_discover::types::{Neighbor, Protocol};
use corelens_topology::crawl_view::{view_with, ViewOptions};
use corelens_topology::{BuildOptions, DeviceIn, LinkKind, Row};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::collection_db as cdb;
use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

/// What the credential use log and the ledger call the live reading.
const PURPOSE: &str = "Read neighbours";

/// How long the one device may take, logins and every command.
const BUDGET: std::time::Duration = std::time::Duration::from_secs(120);

/// Which device to log in to, and with which saved login first.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NeighboursInput {
    pub project_id: String,
    /// Where the device is logged in to.
    pub address: String,
    /// The saved login offered first: the device's own, or the project's.
    pub credential_id: String,
    pub port: Option<u16>,
}

/// One command of the live reading and how the device answered it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub command: String,
    /// `ok`, `unsupported`, `timeout`, `parse_error`, …
    pub status: String,
}

/// A device's CDP and LLDP neighbours, from a kept run or from the device.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceNeighbours {
    /// `run`: read from the newest collection run. `live`: the device was
    /// asked now. `noRun`: the project has no collection run to read.
    /// `notInRun`: its newest run did not collect this device. `failed`:
    /// the device was dialled and could not be read; `failure` says why.
    pub state: &'static str,
    pub run_id: Option<String>,
    /// When it was read: the run's end, or now.
    pub read_ms: Option<i64>,
    /// What the device calls itself.
    pub hostname: Option<String>,
    /// The catalog that reads it.
    pub os: Option<String>,
    pub neighbors: Vec<Neighbor>,
    /// Its bundles whose members are among `neighbors`' ports, so two
    /// cables of one bundle are drawn as the one link they are.
    pub port_channels: Vec<PortChannel>,
    /// Every neighbour command a live reading sent, in order.
    pub commands: Vec<Asked>,
    /// Why a live reading ended early: `auth`, `host_key`, `timeout`, …
    pub failure: Option<String>,
}

impl DeviceNeighbours {
    fn of(state: &'static str) -> Self {
        DeviceNeighbours {
            state,
            ..Default::default()
        }
    }
}

/// Whether a planned step is one of a catalog's CDP or LLDP neighbour
/// commands: it fills the neighbour table, and is neither the LACP
/// partner table (a system ID and a port number, no neighbour's name) nor
/// a controller's list of what its access points hear.
pub(crate) fn neighbour_step(step: &Step) -> bool {
    let cmd = step.cmd.to_ascii_lowercase();
    step.feeds.iter().any(|t| t == "neighbor") && !cmd.contains("lacp") && !cmd.contains(" ap ")
}

/// A name as two sightings of one device agree on it: case and a domain
/// suffix aside. An address is left whole.
fn name_key(name: &str) -> String {
    let name = name.trim();
    if name.parse::<std::net::IpAddr>().is_ok() {
        return name.to_string();
    }
    name.split('.').next().unwrap_or("").to_ascii_lowercase()
}

/// What the builder makes of `input`, for the collected device at
/// `address` (an address, or the host name it was dialled by) or, failing
/// that, called `name`: the neighbours CDP or LLDP reported on its ports,
/// and its bundles. `None` where `input` holds no such device.
fn neighbours_in(
    input: &[DeviceIn],
    options: &BuildOptions,
    address: &str,
    name: &str,
) -> Option<(String, Vec<Neighbor>, Vec<PortChannel>)> {
    let mut graph = corelens_topology::build_with(input, options);
    graph
        .links
        .retain(|l| matches!(l.kind, LinkKind::Cdp | LinkKind::Lldp));
    let view = view_with(&graph, &ViewOptions::default());
    let collected = || {
        view.devices
            .iter()
            .filter(|d| !matches!(d.reached_by, ReachedBy::Reported))
    };
    let address = address.trim();
    let wanted = name_key(name);
    let at = |d: &&corelens_discover::crawl::CrawledDevice| {
        !address.is_empty() && (d.address == address || d.probe_target == address)
    };
    let holds = |d: &&corelens_discover::crawl::CrawledDevice| {
        !address.is_empty() && d.addresses.iter().any(|a| a.ip == address)
    };
    let called = |d: &&corelens_discover::crawl::CrawledDevice| {
        !wanted.is_empty() && name_key(&d.hostname) == wanted
    };
    // A device dialled by a host name has that name for its host and no
    // address by it: it is the device the run holds under the host as it
    // was typed, whatever it calls itself and whatever tables were read.
    let dialled = || {
        let id = &input
            .iter()
            .find(|d| !address.is_empty() && d.host.trim().eq_ignore_ascii_case(address))?
            .device_id;
        let node = graph
            .nodes
            .iter()
            .find(|n| n.device_ids.iter().any(|x| x == id))?;
        collected().find(|d| d.hostname == node.name)
    };
    // The address it was reached on first, then the host it was dialled
    // by, then any address it holds, then its name: an address may be
    // shared, and a name is only typed.
    let device = collected()
        .find(at)
        .or_else(dialled)
        .or_else(|| collected().find(holds))
        .or_else(|| collected().find(called))?;
    let neighbors: Vec<Neighbor> = device
        .neighbors
        .iter()
        .filter(|n| matches!(n.discovered_by, Protocol::Cdp | Protocol::Lldp))
        .cloned()
        .collect();
    let ports: std::collections::BTreeSet<&str> = neighbors
        .iter()
        .filter_map(|n| n.local_interface.as_deref())
        .collect();
    let port_channels = device
        .port_channels
        .iter()
        .filter(|p| p.members.iter().any(|m| ports.contains(m.as_str())))
        .cloned()
        .collect();
    Some((device.hostname.clone(), neighbors, port_channels))
}

/// Whether run `run_id` logged in at `address` on another port than the
/// device drawn there as `name` is logged in to on.
fn another_box_met(
    conn: &rusqlite::Connection,
    project: &str,
    run_id: &str,
    address: &str,
    name: &str,
) -> bool {
    let met = || {
        let ports = cdb::login_ports(conn, run_id).ok()?;
        let row = cdb::list_devices(conn, run_id)
            .ok()?
            .into_iter()
            .find(|d| d.host.eq_ignore_ascii_case(address.trim()))?;
        ports.get(&row.device_id).copied()
    };
    let Some((port, false)) = met() else {
        return false;
    };
    let drawn = crate::db::load_project(conn, project)
        .ok()
        .flatten()
        .map(|p| crate::mcp::project::devices(&p.document))
        .unwrap_or_default();
    let mut there = drawn
        .iter()
        .filter(|d| d.answers_at(address) && d.calls_itself(name));
    there.next().is_some_and(|d| {
        crate::device_port::of_device(conn, project, &drawn, d, address.trim(), 22) != port
    })
}

/// The newest collection run of `project` that collected something and is
/// not still running, read for the device at `address` or called `name`.
pub(crate) fn stored(
    conn: &rusqlite::Connection,
    project: &str,
    address: &str,
    name: &str,
) -> CmdResult<DeviceNeighbours> {
    let runs = cdb::list_runs(conn, project).map_err(|e| e.to_string())?;
    let Some(run) = runs.into_iter().find(crate::query::answerable) else {
        return Ok(DeviceNeighbours::of("noRun"));
    };
    let input = cdb::topology_input(conn, &run.id).map_err(|e| e.to_string())?;
    let options = crate::collection::topology_options(conn, project);
    // What the run met at the address may be another box, on another port:
    // the device is then in the run by its name or not at all.
    let address = if another_box_met(conn, project, &run.id, address, name) {
        ""
    } else {
        address
    };
    // The catalog that read it, off the run's own record of the device.
    let os_of = |hostname: &str| {
        input
            .iter()
            .find(|d| name_key(&d.prompt_name()) == name_key(hostname))
            .and_then(|d| d.os.clone())
    };
    Ok(match neighbours_in(&input, &options, address, name) {
        Some((hostname, neighbors, port_channels)) => DeviceNeighbours {
            state: "run",
            read_ms: Some(run.finished_ms.unwrap_or(run.started_ms)),
            os: os_of(&hostname),
            hostname: Some(hostname),
            neighbors,
            port_channels,
            run_id: Some(run.id),
            ..Default::default()
        },
        None => DeviceNeighbours {
            run_id: Some(run.id),
            read_ms: Some(run.finished_ms.unwrap_or(run.started_ms)),
            ..DeviceNeighbours::of("notInRun")
        },
    })
}

/// The device's own name off a prompt: what stands before its `#`, `>` or
/// `$`, without a user and an `@` in front.
trait PromptName {
    fn prompt_name(&self) -> String;
}

impl PromptName for DeviceIn {
    fn prompt_name(&self) -> String {
        let p = self
            .prompt
            .trim()
            .trim_end_matches(['#', '>', '$', ' ', ')'])
            .trim();
        p.rsplit('@').next().unwrap_or(p).to_string()
    }
}

/// One device's run as the builder reads a collected device: its rows by
/// table, each command's rows joined as a collection joins them.
fn device_in(run: &DeviceRun) -> DeviceIn {
    let mut stored: Vec<(String, corelens_collect::tables::Normalised)> = Vec::new();
    for r in run.results.iter().filter(|r| r.outcome.status == "ok") {
        let rows = corelens_collect::tables::rows_of(&r.step.parser, &r.outcome);
        stored.extend(
            corelens_collect::tables::rows_for_step(&r.step, &rows)
                .into_iter()
                .map(|n| (r.step.id.clone(), n)),
        );
    }
    corelens_collect::tables::across_commands(&mut stored, |s| s.as_str());
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (command, n) in stored {
        tables.entry(n.table).or_default().push(Row {
            command,
            columns: n.columns,
            extra: n.extra,
            at: None,
        });
    }
    DeviceIn {
        device_id: "device".into(),
        host: run.host.clone(),
        os: run.os.clone(),
        role: run.role.clone(),
        prompt: run.prompt.clone(),
        version_text: run.version_text.clone(),
        tables,
    }
}

/// What one device's run, held to its neighbour commands, says of who is
/// on its ports.
pub(crate) fn live_reading(run: &DeviceRun, read_ms: i64) -> DeviceNeighbours {
    let commands = run
        .results
        .iter()
        .map(|r| Asked {
            command: r.step.cmd.clone(),
            status: r.outcome.status.clone(),
        })
        .collect();
    // A device that was never identified answered nothing to read.
    if run.os.is_none() {
        return DeviceNeighbours {
            failure: Some(run.failure.clone().unwrap_or_else(|| "unrecognised".into())),
            commands,
            ..DeviceNeighbours::of("failed")
        };
    }
    let input = [device_in(run)];
    let found = neighbours_in(&input, &BuildOptions::default(), &run.host, "");
    // A run cut short with nothing read is a failure; one that read its
    // tables before its time ran out is still a reading.
    let read_something = run.results.iter().any(|r| r.outcome.status == "ok");
    if run.failure.is_some() && !read_something {
        return DeviceNeighbours {
            failure: run.failure.clone(),
            os: run.os.clone(),
            commands,
            ..DeviceNeighbours::of("failed")
        };
    }
    // What was read names no device as the one dialled: said as a reading
    // that failed, never as a device with no neighbours.
    let Some((hostname, neighbors, port_channels)) = found else {
        return DeviceNeighbours {
            failure: Some(run.failure.clone().unwrap_or_else(|| "unread".into())),
            os: run.os.clone(),
            commands,
            ..DeviceNeighbours::of("failed")
        };
    };
    DeviceNeighbours {
        state: "live",
        run_id: None,
        read_ms: Some(read_ms),
        hostname: Some(hostname).filter(|h| !h.is_empty()),
        os: run.os.clone(),
        neighbors,
        port_channels,
        commands,
        failure: run.failure.clone(),
    }
}

/// The device's CDP and LLDP neighbours as the open project's newest
/// collection run holds them. Nothing is asked of any device.
#[tauri::command(async)]
pub fn device_neighbours(
    state: State<'_, AppState>,
    project_id: String,
    address: String,
    name: String,
) -> CmdResult<DeviceNeighbours> {
    crate::commands::not_another_project(&state, &project_id)?;
    crate::db::reading(&state.db, |conn| {
        stored(conn, project_id.trim(), &address, &name)
    })
}

/// An address or a host name, and nothing a session could take for more.
fn plain_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'))
}

/// One device asked, now, who CDP and LLDP say is on its ports.
///
/// One login to the one address given: the saved login named first, then,
/// only when the device refuses it, the project's other saved logins in
/// their order. It is identified as a collection identifies it and sent
/// its catalog's neighbour commands, each through the collector's
/// read-only guard. No neighbour is contacted and nothing is written but
/// the host key of a device met for the first time, the login it accepted
/// and the record that it was asked.
#[tauri::command]
pub async fn device_neighbours_live(
    app: AppHandle,
    state: State<'_, AppState>,
    input: NeighboursInput,
) -> CmdResult<DeviceNeighbours> {
    // It logs in to a device: refused while view only, before a login is
    // read or anything is dialled.
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    crate::commands::not_another_project(&state, &input.project_id)?;
    state.limiter.allow(crate::ratelimit::Job::DeviceLinks)?;
    let host = input.address.trim().to_string();
    if host.is_empty() {
        return Err("That device has no address to connect to.".into());
    }
    if !plain_host(&host) {
        return Err(format!("{host} is not an address or a host name."));
    }
    let credential_id = input.credential_id.trim().to_string();
    if credential_id.is_empty() {
        return Err("A saved login is needed to read a device's neighbours.".into());
    }
    let port = crate::device_port::for_page(
        &state,
        None,
        &host,
        input.port,
        crate::device_port::Over::Ssh,
    );
    let project = crate::commands::open_project(&state);
    let chain = crate::vault_commands::ssh_login_chain_for(
        &state,
        project.as_deref(),
        &credential_id,
        true,
        (&host, port),
    )?;
    if chain.logins.is_empty() {
        return Err("A saved login is needed to read a device's neighbours.".into());
    }
    let catalogs = crate::collection::load_catalogs(&app)?;
    let remembered_os = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let project = project.as_deref().unwrap_or_default();
        let elsewhere =
            cdb::hosts_met_on_another_port(&conn, project, port).map_err(|e| e.to_string())?;
        let mut os = cdb::last_os_by_host(&conn, project).unwrap_or_default();
        os.retain(|host, _| !elsewhere.contains(host));
        os
    };
    let location = crate::collection::session_start(&app)?;
    let host_keys = crate::discovery::load_host_keys(&state)?;
    let memory =
        crate::vault_commands::AcceptedLogins::load(&state, project.as_deref().unwrap_or_default());
    let options = RunOptions {
        engine: Some(crate::collection::rust_engine(&app)?),
        remembered_os,
        older_ssh_needed: corelens_collect::run::OlderSshNeeded::from_earlier_runs(
            memory.older_ssh_hosts(),
        ),
        device_budget: Some(BUDGET),
        only: Some(neighbour_step),
        ..RunOptions::default()
    };
    // One at a time with collections: both drive the one engine.
    let _ticket = state.jobs.start(crate::jobs::Kind::Collect)?;
    // In the ledger before the device is dialled; a reading that cannot
    // be recorded is not made.
    let place = crate::device_port::place(&host, port);
    crate::device_ledger::device_action(&state, PURPOSE, &place, Some(&credential_id))?;
    let known_host_key = host_keys.lock().ok().and_then(|k| k.known(&host, port));
    let target = Target {
        host: host.clone(),
        port,
        os_hint: None,
        role_override: None,
        known_host_key,
        transport: Default::default(),
        via: Vec::new(),
    };
    let mut engine = location.start().await?;
    let mut taken = 0usize;
    let mut run = collect_device(
        &mut engine,
        &catalogs,
        &target,
        &crate::collection::auth_of(&chain.logins[0].1),
        &options,
        &Quiet,
    )
    .await;
    // Only a refused login moves on to the next.
    for (i, (_, login)) in chain.logins.iter().enumerate().skip(1) {
        if !run.login_refused() {
            break;
        }
        run = collect_device(
            &mut engine,
            &catalogs,
            &target,
            &crate::collection::auth_of(login),
            &options,
            &Quiet,
        )
        .await;
        taken = i;
    }
    CollectorSession::quit(engine).await;
    for (i, (id, _)) in chain.logins.iter().take(taken + 1).enumerate() {
        let what = if i == 0 {
            PURPOSE.to_string()
        } else {
            format!("{PURPOSE} (fallback login)")
        };
        crate::vault_commands::note_use(&state, project.as_deref(), id, &what, &place);
    }
    // The login it took is the first the next job offers it; one that
    // refused every login no longer counts as taking the one remembered.
    if run.logged_in {
        let name = Some(run.prompt.trim_end_matches(['#', '>', '$', ' ']).trim())
            .filter(|n| !n.is_empty());
        chain.accepted(&state, taken, name);
    } else if run.login_refused() {
        chain.refused_all(&state);
    }
    if let (true, Some(key)) = (run.host_key_first_seen, run.host_key.clone()) {
        if let Ok(mut k) = host_keys.lock() {
            k.remember(&host, port, &key);
        }
        crate::discovery::persist_host_keys(&app, &host_keys);
    }
    Ok(live_reading(&run, crate::db::now_ms()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    fn campus() -> corelens_sim::Network {
        corelens_sim::Network::load(repo().join("crates/corelens-sim/networks/campus")).unwrap()
    }

    fn ios() -> corelens_catalog::Catalog {
        corelens_catalog::load_dir(&repo().join("resources/catalog"))
            .unwrap()
            .into_iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap()
    }

    fn options(only: Option<fn(&Step) -> bool>) -> RunOptions {
        RunOptions {
            engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                repo().join("resources/templates/ntc"),
            ))),
            only,
            ..Default::default()
        }
    }

    /// Each device of the campus as a collection reads it from its replies.
    fn runs(only: Option<fn(&Step) -> bool>) -> Vec<DeviceRun> {
        let catalog = ios();
        campus()
            .devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
                corelens_collect::reply::device_run_from_replies(
                    &catalog,
                    &d.spec.address,
                    &format!("{}#", d.spec.name),
                    reply,
                    &options(only),
                    1_767_225_600_000 + i as u64 * 1000,
                )
            })
            .collect()
    }

    fn cables(n: &DeviceNeighbours) -> Vec<String> {
        let mut out: Vec<String> = n
            .neighbors
            .iter()
            .map(|x| {
                format!(
                    "{} {} {}",
                    x.local_interface.as_deref().unwrap_or("-"),
                    x.short_name,
                    x.remote_interface.as_deref().unwrap_or("-")
                )
            })
            .collect();
        out.sort();
        out
    }

    /// DIST-1's ten cables, as its CDP and LLDP tables name them.
    const DIST_1: [&str; 10] = [
        "Twe1/0/1 ACC-1 Te1/1/1",
        "Twe1/0/2 ACC-1 Te1/1/2",
        "Twe1/0/23 DIST-2 Twe1/0/23",
        "Twe1/0/24 DIST-2 Twe1/0/24",
        "Twe1/0/3 ACC-2 Te1/1/1",
        "Twe1/0/4 ACC-2 Te1/1/2",
        "Twe1/0/5 ACC-3 Te1/1/1",
        "Twe1/0/6 ACC-3 Te1/1/2",
        "Twe1/1/1 CORE-1 Twe1/0/1",
        "Twe1/1/2 CORE-2 Twe1/0/1",
    ];

    #[test]
    fn the_filter_keeps_only_cdp_and_lldp_neighbour_commands_of_every_catalog() {
        let catalogs = corelens_catalog::load_dir(&repo().join("resources/catalog")).unwrap();
        let kept = |os: &str| -> Vec<String> {
            let c = catalogs.iter().find(|c| c.os == os).unwrap();
            c.commands
                .iter()
                .filter(|cmd| {
                    neighbour_step(&Step {
                        id: cmd.id.clone(),
                        cmd: cmd.cmd.clone(),
                        gate: cmd.gate.clone(),
                        because: vec![],
                        parser: cmd.parser.clone(),
                        feeds: cmd.feeds.clone(),
                        weight: cmd.weight(),
                        timeout: cmd.timeout(),
                        verified: cmd.verified,
                        context: None,
                        scope: None,
                    })
                })
                .map(|cmd| cmd.cmd.clone())
                .collect()
        };
        // The LACP partner table and a controller's list of what its
        // access points hear fill the same table and are not asked.
        assert_eq!(
            kept("cisco_ios"),
            ["show cdp neighbors detail", "show lldp neighbors detail"]
        );
        assert_eq!(
            kept("cisco_nxos"),
            ["show cdp neighbors detail", "show lldp neighbors detail"]
        );
        assert_eq!(kept("arista_eos"), ["show lldp neighbors detail"]);
        assert_eq!(kept("juniper_junos"), ["show lldp neighbors"]);
        assert_eq!(kept("panos"), ["show lldp neighbors all"]);
        assert_eq!(kept("cisco_wlc_aireos"), ["show cdp neighbors detail"]);
        // Nothing kept on any catalog reads anything but the neighbour table.
        for c in &catalogs {
            for cmd in kept(&c.os) {
                let lower = cmd.to_ascii_lowercase();
                assert!(!lower.contains("lacp"), "{}: {cmd}", c.os);
                for other in ["running-config", "mac address", "arp", "route"] {
                    assert!(!lower.contains(other), "{}: {cmd}", c.os);
                }
            }
        }
    }

    #[test]
    fn a_live_reading_sends_the_neighbour_commands_alone_and_lists_each_cable() {
        // The simulator's replies name each neighbour at the loopback
        // address it listens on, which names no device to anything but the
        // simulator. Here they carry the management addresses the network
        // is written with, as a device's own tables do.
        let net = campus();
        let d = net
            .devices
            .iter()
            .find(|d| d.spec.name == "DIST-1")
            .unwrap();
        let reply = |cmd: &str| {
            d.replies
                .get(&corelens_sim::network::slug(cmd))
                .map(|r| r.replace("127.31.1.", "10.255.1."))
        };
        let dist = &corelens_collect::reply::device_run_from_replies(
            &ios(),
            "192.0.2.11",
            "DIST-1#",
            reply,
            &options(Some(neighbour_step)),
            1_767_225_600_000,
        );
        let sent: Vec<&str> = dist.results.iter().map(|r| r.step.cmd.as_str()).collect();
        assert_eq!(
            sent,
            ["show cdp neighbors detail", "show lldp neighbors detail"]
        );
        let read = live_reading(dist, 42);
        assert_eq!(read.state, "live");
        assert_eq!(read.read_ms, Some(42));
        assert_eq!(read.hostname.as_deref(), Some("DIST-1"));
        assert_eq!(read.os.as_deref(), Some("cisco_ios"));
        assert_eq!(read.failure, None);
        assert_eq!(cables(&read), DIST_1);
        assert_eq!(
            read.commands,
            [
                Asked {
                    command: "show cdp neighbors detail".into(),
                    status: "ok".into()
                },
                Asked {
                    command: "show lldp neighbors detail".into(),
                    status: "ok".into()
                },
            ]
        );
        let core = read
            .neighbors
            .iter()
            .find(|n| n.short_name == "CORE-1")
            .unwrap();
        assert_eq!(core.addresses[0].ip, "10.255.1.1");
        assert!(
            core.platform
                .as_deref()
                .is_some_and(|p| p.contains("C9500-24Y4C")),
            "{:?}",
            core.platform
        );
        assert_ne!(core.class, corelens_discover::types::DeviceClass::Unknown);
        assert!(matches!(core.discovered_by, Protocol::Cdp | Protocol::Lldp));
        // Nothing but the neighbour tables was read, so no bundle is known.
        assert!(read.port_channels.is_empty());
    }

    #[test]
    fn a_device_that_was_not_identified_is_a_failed_reading_with_its_reason() {
        let run = DeviceRun {
            host: "192.0.2.9".into(),
            failure: Some("auth".into()),
            ..Default::default()
        };
        let read = live_reading(&run, 1);
        assert_eq!(read.state, "failed");
        assert_eq!(read.failure.as_deref(), Some("auth"));
        assert!(read.neighbors.is_empty());
    }

    /// Two boxes behind one address, each on its own port: what the run read
    /// of the one it logged in to is not shown as the other's neighbours.
    #[test]
    fn the_box_on_another_port_of_the_address_is_not_the_device() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let conn = state.db.lock().unwrap();
        let run = crate::collection::write_offline_run(&conn, "p1", &runs(None)).unwrap();
        let met = cdb::list_devices(&conn, &run)
            .unwrap()
            .into_iter()
            .find(|d| d.host == "127.31.1.11")
            .unwrap();
        cdb::set_login_port(&conn, &run, &met.device_id, 2202, false).unwrap();
        let mut package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
        let at = serde_json::json!([{ "id": "a", "label": "", "address": "127.31.1.11", "isPrimary": true }]);
        package.document["pages"][0]["nodes"] = serde_json::json!([
            { "id": "a", "type": "device", "data": { "label": "EDGE-A", "hostname": "EDGE-A", "addresses": at } },
            { "id": "b", "type": "device", "data": { "label": "DIST-1", "hostname": "DIST-1", "sshPort": 2202, "addresses": at } },
        ]);
        crate::db::upsert_project(&conn, &package).unwrap();
        assert_eq!(
            stored(&conn, "p1", "127.31.1.11", "EDGE-A").unwrap().state,
            "notInRun"
        );
        let own = stored(&conn, "p1", "127.31.1.11", "DIST-1").unwrap();
        assert_eq!(own.state, "run");
        assert_eq!(cables(&own), DIST_1);
        // What was learned of the host on that port is not taken for a
        // login on another.
        let elsewhere = |port| cdb::hosts_met_on_another_port(&conn, "p1", port).unwrap();
        assert!(elsewhere(22).contains("127.31.1.11"));
        assert!(!elsewhere(2202).contains("127.31.1.11"));
    }

    #[test]
    fn the_newest_run_is_read_for_the_device_by_address_or_by_name() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let conn = state.db.lock().unwrap();
        // No run yet.
        assert_eq!(
            stored(&conn, "p1", "127.31.1.11", "DIST-1").unwrap().state,
            "noRun"
        );
        let run = crate::collection::write_offline_run(&conn, "p1", &runs(None)).unwrap();
        // By the address the run reached it on.
        let by_address = stored(&conn, "p1", "127.31.1.11", "").unwrap();
        assert_eq!(by_address.state, "run");
        assert_eq!(by_address.run_id.as_deref(), Some(run.as_str()));
        assert_eq!(by_address.hostname.as_deref(), Some("DIST-1"));
        assert_eq!(by_address.os.as_deref(), Some("cisco_ios"));
        assert_eq!(cables(&by_address), DIST_1);
        assert!(by_address.commands.is_empty());
        // The run read its bundles too: the cables of one are one link.
        let bundles: Vec<(&str, &[String])> = by_address
            .port_channels
            .iter()
            .map(|p| (p.name.as_str(), p.members.as_slice()))
            .collect();
        assert!(
            bundles.contains(&(
                "Po11",
                &["Twe1/0/1".to_string(), "Twe1/0/2".to_string()][..]
            )),
            "{bundles:?}"
        );
        // By an address on one of its interfaces, and by its name with a
        // domain and in another case.
        assert_eq!(
            cables(&stored(&conn, "p1", "10.0.0.11", "").unwrap()),
            DIST_1
        );
        assert_eq!(
            cables(&stored(&conn, "p1", "", "dist-1.example.test").unwrap()),
            DIST_1
        );
        // A device the run did not collect.
        let absent = stored(&conn, "p1", "192.0.2.77", "EDGE-9").unwrap();
        assert_eq!(absent.state, "notInRun");
        assert_eq!(absent.run_id.as_deref(), Some(run.as_str()));
        assert!(absent.neighbors.is_empty());
        // Another project's run is not this project's.
        assert_eq!(
            stored(&conn, "p2", "127.31.1.11", "DIST-1").unwrap().state,
            "noRun"
        );
    }

    /// DIST-1 as a collection reads it, dialled at `host`.
    fn dist_1(host: &str, only: Option<fn(&Step) -> bool>) -> DeviceRun {
        let net = campus();
        let d = net
            .devices
            .iter()
            .find(|d| d.spec.name == "DIST-1")
            .unwrap();
        let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
        corelens_collect::reply::device_run_from_replies(
            &ios(),
            host,
            "DIST-1#",
            reply,
            &options(only),
            1_767_225_600_000,
        )
    }

    #[test]
    fn a_device_dialled_by_a_host_name_is_read_as_one_dialled_by_its_address_is() {
        // A live reading holds the neighbour tables alone: no address of
        // the device's own, and a host name is not one. The device read is
        // still the device that was dialled.
        for host in ["192.0.2.11", "dist-1.example.test", "DIST-1.Example.Test"] {
            let read = live_reading(&dist_1(host, Some(neighbour_step)), 42);
            assert_eq!(read.state, "live", "{host}");
            assert_eq!(read.failure, None, "{host}");
            assert_eq!(read.hostname.as_deref(), Some("DIST-1"), "{host}");
            assert_eq!(cables(&read), DIST_1, "{host}");
        }
    }

    #[test]
    fn a_reading_that_finds_no_device_is_a_failure_and_never_an_empty_list() {
        // Identified, its commands answered, and still nothing to say
        // whose tables they are: that is not "this device has no
        // neighbours".
        let mut run = dist_1("192.0.2.11", Some(neighbour_step));
        run.host = String::new();
        let read = live_reading(&run, 1);
        assert_eq!(read.state, "failed");
        assert_eq!(read.failure.as_deref(), Some("unread"));
        assert!(read.neighbors.is_empty());
        assert_eq!(read.commands.len(), 2);
    }

    #[test]
    fn the_newest_run_is_read_for_a_device_it_dialled_by_a_host_name() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let conn = state.db.lock().unwrap();
        let mut all = runs(None);
        let at = all.iter().position(|r| r.host == "127.31.1.11").unwrap();
        all[at] = dist_1("dist-1.example.test", None);
        crate::collection::write_offline_run(&conn, "p1", &all).unwrap();
        // Drawn under a name of the person's own, with the host name it is
        // dialled by as its address, in whatever case it was typed.
        for typed in ["dist-1.example.test", "Dist-1.Example.Test"] {
            let read = stored(&conn, "p1", typed, "Distribution A").unwrap();
            assert_eq!(read.state, "run", "{typed}");
            assert_eq!(read.hostname.as_deref(), Some("DIST-1"), "{typed}");
            assert_eq!(cables(&read), DIST_1, "{typed}");
        }
        // Another host name is another device.
        assert_eq!(
            stored(&conn, "p1", "dist-9.example.test", "Distribution A")
                .unwrap()
                .state,
            "notInRun"
        );
    }

    #[test]
    fn only_what_cdp_or_lldp_reported_is_a_neighbour() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let conn = state.db.lock().unwrap();
        crate::collection::write_offline_run(&conn, "p1", &runs(None)).unwrap();
        for d in campus().devices {
            let read = stored(&conn, "p1", &d.spec.address, &d.spec.name).unwrap();
            assert_eq!(read.state, "run", "{}", d.spec.name);
            assert!(!read.neighbors.is_empty(), "{}", d.spec.name);
            for n in &read.neighbors {
                assert!(
                    matches!(n.discovered_by, Protocol::Cdp | Protocol::Lldp),
                    "{} lists {} by {:?}",
                    d.spec.name,
                    n.short_name,
                    n.discovered_by
                );
                assert!(n.local_interface.is_some(), "{}: {n:?}", d.spec.name);
            }
        }
    }

    #[test]
    fn the_input_takes_an_address_a_saved_login_and_nothing_typed() {
        let ok: NeighboursInput = serde_json::from_value(serde_json::json!({
            "projectId": "p1", "address": "192.0.2.10", "credentialId": "cred-ssh", "port": 22
        }))
        .unwrap();
        assert_eq!(ok.address, "192.0.2.10");
        assert!(serde_json::from_value::<NeighboursInput>(serde_json::json!({
            "projectId": "p1", "address": "192.0.2.10", "credentialId": "cred-ssh", "password": "not-a-real-password"
        }))
        .is_err());
        assert!(plain_host("192.0.2.10") && plain_host("sw1.example.test"));
        assert!(!plain_host("192.0.2.10; reload") && !plain_host("") && !plain_host("a b"));
    }
}
