//! The catalog collector, through the real Python sidecar (scrapli and
//! TextFSM, as the app runs it), reads simulated devices: it recognises the
//! platform, runs the plan, parses the replies, and a scenario's fault is in
//! the rows it stores.
//!
//! Needs the development sidecar (`sidecar/.venv`, or
//! `CORELENS_SIDECAR_PYTHON`); without one each test says so and passes.

use std::path::PathBuf;

use corelens_catalog::load_dir;
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};
use corelens_sim::{Network, Simulator};
use serde_json::Value;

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

async fn collect(network: &str, scenario: Option<&str>, host: &str) -> Option<DeviceRun> {
    collect_asked(network, scenario, host)
        .await
        .map(|(run, _)| run)
}

/// The run, and every command the simulated network was asked.
async fn collect_asked(
    network: &str,
    scenario: Option<&str>,
    host: &str,
) -> Option<(DeviceRun, Vec<corelens_sim::console::Asked>)> {
    collect_with(network, scenario, host, &RunOptions::default()).await
}

async fn collect_with(
    network: &str,
    scenario: Option<&str>,
    host: &str,
    options: &RunOptions,
) -> Option<(DeviceRun, Vec<corelens_sim::console::Asked>)> {
    let location = dev_sidecar().or_else(|| {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        None
    })?;
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join(network),
    )
    .unwrap();
    let scenario = scenario.map(|s| net.scenario(s).unwrap());
    let sim = Simulator::start(&net, scenario.as_ref(), 0).await.unwrap();
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut sidecar = Sidecar::spawn(&location).await.expect("the sidecar starts");
    let target = Target {
        host: host.into(),
        port: sim.port(),
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let auth = Auth {
        username: "sim".into(),
        password: "not-a-real-password".into(),
        enable: Some("not-a-real-enable".into()),
        private_key: None,
    };
    let run = collect_device(&mut sidecar, &catalogs, &target, &auth, options, &Quiet).await;
    sidecar.quit().await;
    Some((run, sim.asked()))
}

fn rows<'a>(run: &'a DeviceRun, cmd: &str) -> &'a [serde_json::Value] {
    let step = run
        .results
        .iter()
        .find(|r| r.step.cmd == cmd)
        .unwrap_or_else(|| {
            panic!(
                "`{cmd}` was not run: {:?}",
                run.results.iter().map(|r| &r.step.cmd).collect::<Vec<_>>()
            )
        });
    assert_eq!(
        step.outcome.status, "ok",
        "`{cmd}`: {:?}",
        step.outcome.error
    );
    &step.outcome.rows
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_collector_reads_a_simulated_distribution_switch_whole() {
    let Some(run) = collect("campus", None, "127.31.1.11").await else {
        return;
    };
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(rows(&run, "show version")[0]["hostname"], "DIST-1");
    let hsrp = rows(&run, "show standby brief");
    assert_eq!(hsrp.len(), 4, "four HSRP groups: {hsrp:?}");
    let ospf = rows(&run, "show ip ospf neighbor");
    assert_eq!(ospf.len(), 2, "both cores: {ospf:?}");
    assert!(
        ospf.iter()
            .all(|r| r["state"].as_str().unwrap_or_default().starts_with("FULL")),
        "{ospf:?}"
    );
    let answered = run
        .results
        .iter()
        .filter(|r| r.outcome.status == "ok")
        .count();
    assert!(
        answered * 10 >= run.results.len() * 9,
        "{answered} of {} answered",
        run.results.len()
    );
    // Its IPv6 traffic filters are asked for under their own step, and an
    // interface with no IPv6 binds nothing.
    let ipv6 = run
        .results
        .iter()
        .find(|r| r.step.cmd == "show ipv6 interface")
        .expect("`show ipv6 interface` is planned");
    assert_eq!(
        (
            ipv6.step.id.as_str(),
            ipv6.step.parser.as_str(),
            ipv6.outcome.status.as_str()
        ),
        (
            "show_ipv6_interface",
            "reader:ios_ipv6_interface_acls",
            "ok"
        )
    );
    assert!(ipv6.outcome.rows.is_empty(), "{:?}", ipv6.outcome.rows);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_adjacency_stuck_in_exstart_is_in_the_collected_rows() {
    let Some(run) = collect("campus", Some("ospf-exstart"), "127.31.1.2").await else {
        return;
    };
    assert_eq!(run.failure, None, "{:?}", run.log);
    let ospf = rows(&run, "show ip ospf neighbor");
    let stuck: Vec<_> = ospf
        .iter()
        .filter(|r| {
            r["state"]
                .as_str()
                .unwrap_or_default()
                .starts_with("EXSTART")
        })
        .collect();
    assert_eq!(stuck.len(), 1, "{ospf:?}");
}

/// A FortiGate's console pages by default (`output more`), and the only way
/// to turn that off is a configuration change. A reading collector answers
/// `--More--` and changes nothing: it types no configuration line, and a
/// reply longer than a page comes back whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paging_fortigate_is_read_whole_and_its_configuration_is_never_touched() {
    let Some((run, asked)) = collect_asked("branch-fortigate", None, "127.33.1.2").await else {
        return;
    };
    assert_eq!(run.failure, None, "{:?}", run.log);
    let configured: Vec<&str> = asked
        .iter()
        .filter(|a| {
            a.device == "FGT-2"
                && (a.command.starts_with("config ") || a.command.starts_with("set "))
        })
        .map(|a| a.command.as_str())
        .collect();
    assert!(
        configured.is_empty(),
        "a read-only collection typed configuration: {configured:?}"
    );
    let interfaces = rows(&run, "get system interface physical");
    assert!(
        interfaces.len() >= 10,
        "a reply longer than a page comes back whole: {} rows",
        interfaces.len()
    );
}

/// A FortiGate collected with no API token: its policy and objects are
/// asked over SSH and read by the CLI reader. With a token the run reads
/// them over REST, and the FortiGate is not asked them over SSH as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fortigate_s_policy_is_read_over_ssh_without_a_token_and_only_over_rest_with_one() {
    let Some((run, asked)) = collect_asked("branch-fortigate", None, "127.33.1.1").await else {
        return;
    };
    assert_eq!(run.failure, None, "{:?}", run.log);
    let policy = run
        .results
        .iter()
        .find(|r| r.step.cmd == "show firewall policy")
        .expect("asked over SSH");
    assert_eq!(
        (policy.step.parser.as_str(), policy.outcome.status.as_str()),
        ("reader:fortios_cli", "ok"),
        "{:?}",
        policy.outcome.error
    );
    let seqs: Vec<Value> = policy
        .outcome
        .rows
        .iter()
        .map(|r| r["policyid"].clone())
        .collect();
    assert_eq!(seqs, vec![Value::from(1), Value::from(2), Value::from(3)]);
    assert_eq!(rows(&run, "show firewall address").len(), 6);
    assert!(asked
        .iter()
        .any(|a| a.device == "FGT-1" && a.command == "show firewall policy"));
    let configured: Vec<&str> = asked
        .iter()
        .filter(|a| {
            a.command.starts_with("config ")
                || a.command.starts_with("edit ")
                || a.command.starts_with("set ")
        })
        .map(|a| a.command.as_str())
        .collect();
    assert!(
        configured.is_empty(),
        "VDOMs are off: no context was entered and nothing configured: {configured:?}"
    );

    let token = RunOptions {
        api: ["fortios".to_string()].into_iter().collect(),
        ..RunOptions::default()
    };
    let Some((run, asked)) = collect_with("branch-fortigate", None, "127.33.1.1", &token).await
    else {
        return;
    };
    assert_eq!(run.failure, None, "{:?}", run.log);
    let times = |c: &str| asked.iter().filter(|a| a.command == c).count();
    for c in [
        "show firewall policy",
        "show firewall address",
        "show firewall addrgrp",
        "show firewall ippool",
    ] {
        assert_eq!(
            times(c),
            0,
            "{c}: {:?}",
            asked.iter().map(|a| &a.command).collect::<Vec<_>>()
        );
    }
    // `show firewall vip` is also the probe for NAT, asked whatever the run reads.
    assert_eq!(times("show firewall vip"), 1);
    let skipped = run
        .plan
        .as_ref()
        .unwrap()
        .skipped
        .iter()
        .find(|s| s.id == "show_firewall_policy")
        .expect("said to be skipped");
    assert!(
        skipped.reason.contains("API collector"),
        "{}",
        skipped.reason
    );
}

/// A fabric leaf collected whole: its access lists with their hits, where
/// they apply (the users' gateway, the terminal lines, NTP) and its RADIUS
/// server come back as rows of their own readers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_collector_reads_an_nx_os_leaf_s_access_lists_bindings_and_aaa_servers() {
    let Some(run) = collect("fabric", None, "127.32.1.11").await else {
        return;
    };
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_nxos"));
    let acl = rows(&run, "show access-lists");
    assert_eq!(acl.len(), 8, "{acl:#?}");
    assert!(
        acl.iter()
            .any(|r| r["acl_name"] == "USERS-IN" && r["hits"] == "412880"),
        "{acl:#?}"
    );
    let bound: Vec<(&str, &str)> = rows(&run, "show running-config aclmgr")
        .iter()
        .map(|r| {
            (
                r["access_list"].as_str().unwrap_or(""),
                r["interface"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        bound,
        vec![
            ("USERS-IN", "Vlan200"),
            ("MGMT-SSH", "vty"),
            ("MGMT-SSH-V6", "vty")
        ]
    );
    assert_eq!(
        rows(&run, "show running-config ntp")[0]["direction"],
        "peer"
    );
    let aaa = rows(
        &run,
        "show running-config | section \"^radius-server|^tacacs-server|^aaa group server\"",
    );
    assert_eq!(
        (
            aaa.len(),
            aaa[0]["address"].as_str(),
            aaa[0]["group"].as_str()
        ),
        (1, Some("10.255.32.245"), Some("RADIUS-MGMT"))
    );
    // The server the configuration named is asked about in the second pass.
    let state = rows(&run, "show radius-server statistics 10.255.32.245");
    assert_eq!(
        (state.len(), state[0]["state"].as_str()),
        (1, Some("not monitored")),
        "{:?}",
        run.log
    );
    assert!(
        run.log
            .iter()
            .any(|l| l == "radius server found: 10.255.32.245"),
        "{:?}",
        run.log
    );
}

/// A Junos access switch collected whole: its filters' terms and counters,
/// the interfaces they are applied to, and its RADIUS and TACACS+ servers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_collector_reads_a_junos_switch_s_filters_bindings_and_aaa_servers() {
    let Some(run) = collect("access-junos", None, "127.37.1.11").await else {
        return;
    };
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("juniper_junos"));
    let terms = rows(
        &run,
        "show configuration firewall | display inheritance | display xml",
    );
    assert_eq!(
        terms.iter().filter(|r| r["_table"] == "acl").count(),
        6,
        "{terms:#?}"
    );
    let counters = rows(&run, "show firewall | display xml");
    assert_eq!(
        counters
            .iter()
            .map(|r| r["hits"].as_str().unwrap_or(""))
            .collect::<Vec<_>>(),
        ["22751", "212", "63"]
    );
    let bound: Vec<(&str, &str)> = rows(
        &run,
        "show configuration interfaces | display inheritance | display xml",
    )
    .iter()
    .map(|r| {
        (
            r["access_list"].as_str().unwrap_or(""),
            r["interface"].as_str().unwrap_or(""),
        )
    })
    .collect();
    assert_eq!(
        bound,
        vec![("USERS-IN", "ge-0/0/12.0"), ("MGMT-IN", "irb.99")]
    );
    for (cmd, proto) in [
        (
            "show configuration system radius-server | display inheritance | display xml",
            "radius",
        ),
        (
            "show configuration system tacplus-server | display inheritance | display xml",
            "tacacs+",
        ),
    ] {
        let aaa = rows(&run, cmd);
        assert_eq!(
            (aaa.len(), aaa[0]["proto"].as_str()),
            (1, Some(proto)),
            "{cmd}"
        );
    }
}
