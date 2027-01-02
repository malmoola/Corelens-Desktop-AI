//! The collector end to end against a scripted session: a device
//! is fingerprinted from its `show version`, its probes set flags, the
//! plan runs light first with the gated commands in and the others
//! skipped with a reason, VRFs found expand the second pass, contexts are
//! entered and left, a raw configuration comes back scrubbed, and an
//! authentication failure ends the run without a second try.
//!
//! The session is [`Scripted`], in this file: it speaks the contract and
//! has no network. It answers `open` for any host, `run` from a script
//! keyed by command, `switch` and `close`, and writes down every request
//! as it arrives. What `collect_device` does with a session's answers is
//! the same whichever engine gave them; the Rust session engine itself is
//! driven against a fake switch in `rust_session_against_a_fake_switch.rs`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_catalog::load_dir;
use corelens_collect::collector::SessionSlot;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target, ViaHop};
use corelens_collect::session::{
    Allowed, Auth, CollectorSession, Reply, SessionError, StartSession,
};
use serde_json::{json, Value};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The failure a device ends with when its engine stopped answering or
/// could not be started: the word the run stores and the page reads.
const ENGINE_FAILED: &str = "engine";

/// The failure a device ends with when the run was stopped while it was
/// being read: the word the run stores and the page reads.
const STOPPED: &str = "stopped";

/// How long past a command's own timeout a scripted session waits on a
/// command its device never answers before it gives the engine up as stuck.
const REPLY_SLACK: Duration = Duration::from_secs(15);

/// The engine went away under a command: nothing more will come from it.
fn engine_gone() -> SessionError {
    SessionError::Closed
}

/// The engine did not answer within `waited`.
fn engine_stuck(waited: Duration) -> SessionError {
    SessionError::Timeout(waited)
}

/// A scripted device and what it has been asked, shared by every session
/// started from it: a session that replaces one that stopped answering
/// sees the same script and the same marks.
///
/// The script is `{ "<cmd>": {"status": "ok", "raw": "...", "rows": [...]}, ... }`;
/// a command not in it is `unsupported`. `contexts` (a JSON list) is what
/// `open` reports as contexts, with kind `vdom`.
///
/// An entry with `"stall": true` is never answered, as a command stuck on
/// a device is not: the session waits the command's timeout and its slack
/// and then says the engine is stuck. `"crash_once": true` makes the engine
/// go away the first time the command is asked, and answers it like any
/// entry after that. `"status_once": "timeout"` answers with that status
/// the first time (with `"once_extra"`'s fields beside the contract's) and
/// as written after.
#[derive(Clone)]
struct Scripted {
    script: Arc<Value>,
    contexts: Arc<Value>,
    /// Whether an engine can be started from here at all.
    starts: bool,
    slack: Duration,
    seen: Arc<Mutex<Seen>>,
}

#[derive(Default)]
struct Seen {
    /// Every request in order: `open`, `run <cmd>`, `switch <context>`
    /// (`-` is the way back out), `close`.
    requests: Vec<String>,
    /// The parser each command was asked to be read with, in order.
    parsers: Vec<(String, String)>,
    /// The commands whose once-only answer has been given.
    once: BTreeSet<String>,
    /// The command a session is stuck on, once it is.
    stalled: Option<String>,
}

/// A scripted device answering from `script`, reporting `contexts`.
fn scripted(script: &Value, contexts: &str) -> Scripted {
    Scripted {
        script: Arc::new(script.clone()),
        contexts: Arc::new(serde_json::from_str(contexts).unwrap()),
        starts: true,
        slack: REPLY_SLACK,
        seen: Arc::default(),
    }
}

impl Scripted {
    /// A session with this device, as a run's slot starts one.
    fn session(&self) -> ScriptedSession {
        ScriptedSession {
            at: self.clone(),
            state: Engine::Up,
        }
    }

    /// What has been asked so far, in order.
    fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().requests.clone()
    }

    /// The parser `cmd` was last asked to be read with.
    fn parser_asked(&self, cmd: &str) -> Option<String> {
        let seen = self.seen.lock().unwrap();
        seen.parsers
            .iter()
            .rev()
            .find(|(c, _)| c == cmd)
            .map(|(_, p)| p.clone())
    }

    /// The command a session is stuck on, once one is.
    fn stalled(&self) -> Option<String> {
        self.seen.lock().unwrap().stalled.clone()
    }

    fn note(&self, request: String) {
        self.seen.lock().unwrap().requests.push(request);
    }

    /// The parser each command was asked to be read with.
    fn note_parser(&self, cmd: &str, parser: &str) {
        let mut seen = self.seen.lock().unwrap();
        seen.parsers.push((cmd.to_string(), parser.to_string()));
    }

    /// Whether this is the first time `mark` is asked for; it is not again.
    fn first_time(&self, mark: String) -> bool {
        self.seen.lock().unwrap().once.insert(mark)
    }
}

impl StartSession for Scripted {
    type Session = ScriptedSession;

    async fn start(&self) -> Result<ScriptedSession, String> {
        if self.starts {
            Ok(self.session())
        } else {
            Err("the session engine could not be started: fixture".into())
        }
    }
}

/// One engine's sessions with a [`Scripted`] device.
struct ScriptedSession {
    at: Scripted,
    state: Engine,
}

/// Whether an engine still answers.
#[derive(Clone, Copy, PartialEq)]
enum Engine {
    Up,
    /// It went away under a command: nothing reaches it any more.
    Gone,
    /// It is stuck on a command: what it is asked arrives, and is never
    /// answered.
    Stuck,
}

impl ScriptedSession {
    /// A request arriving: written down where it arrives at all, and
    /// refused by an engine that no longer answers.
    fn asked(&mut self, request: String) -> Result<(), SessionError> {
        match self.state {
            Engine::Gone => Err(engine_gone()),
            Engine::Stuck => {
                self.at.note(request);
                Err(engine_stuck(self.at.slack))
            }
            Engine::Up => {
                self.at.note(request);
                Ok(())
            }
        }
    }
}

/// A reply as an engine sends one: the contract's fields, and anything
/// else beside them.
fn reply(value: Value) -> Result<Reply, SessionError> {
    Ok(serde_json::from_value(value).expect("a reply in the contract's shape"))
}

impl CollectorSession for ScriptedSession {
    async fn open(
        &mut self,
        session: &str,
        host: &str,
        _port: u16,
        _os: &str,
        auth: &Auth,
        _spec: &Value,
        _connect_ms: u64,
        _auth_ms: u64,
        _known: Option<&str>,
        transport: &str,
        via: &[ViaHop],
    ) -> Result<Reply, SessionError> {
        self.asked("open".into())?;
        let via: Vec<&str> = via.iter().map(|v| v.host.as_str()).collect();
        // Through 192.0.2.66 nothing lands, so the fall back to a direct session can be tested.
        if via.contains(&"192.0.2.66") {
            return reply(
                json!({"id": null, "status": "error", "session": session, "error": "through 192.0.2.66: the next device could not be reached from the one before it"}),
            );
        }
        // Through 192.0.2.68 the far device shows a key that is not the one kept.
        if via.contains(&"192.0.2.68") {
            return reply(
                json!({"id": null, "status": "host_key", "session": session, "error": "through 192.0.2.68: another key", "far_key_refused": true}),
            );
        }
        // Through 192.0.2.67 the far device refuses the login, so what follows a refusal on the way can be tested.
        if via.contains(&"192.0.2.67") {
            return reply(
                json!({"id": null, "status": "auth", "session": session, "error": "through 192.0.2.67: the next device did not accept the login"}),
            );
        }
        if !via.is_empty() {
            return reply(
                json!({"id": null, "status": "ok", "session": session, "device": host, "prompt": "FAKE#", "contexts": [], "context_kind": null, "host_key": null, "host_key_first_seen": false, "via": via}),
            );
        }
        // 192.0.2.23 answers telnet and nothing on SSH, so the fallback can be tested.
        if host == "192.0.2.23" && transport != "telnet" {
            return reply(
                json!({"id": null, "status": "timeout", "session": session, "error": "connection timed out", "not_opened": "no_answer"}),
            );
        }
        // A password the device does not like fails authentication, so the lockout rule can be tested.
        if auth.password == "wrong-password-fixture" {
            return reply(
                json!({"id": null, "status": "auth", "session": session, "error": "authentication failed"}),
            );
        }
        let kind = if self.at.contexts.as_array().is_some_and(|a| !a.is_empty()) {
            json!("vdom")
        } else {
            Value::Null
        };
        reply(
            json!({"id": null, "status": "ok", "session": session, "device": host, "prompt": "FAKE#", "contexts": *self.at.contexts, "context_kind": kind}),
        )
    }

    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        _also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SessionError> {
        let cmd = cmd.as_str();
        self.asked(format!("run {cmd}"))?;
        self.at.note_parser(cmd, parser);
        let entry = self.at.script.get(cmd);
        let flag =
            |key: &str| entry.and_then(|e| e.get(key)).and_then(Value::as_bool) == Some(true);
        if flag("stall") {
            // Said where a test can see it, so it can act once the command
            // is stuck rather than guess when it is.
            self.at.seen.lock().unwrap().stalled = Some(cmd.to_string());
            self.state = Engine::Stuck;
            let waited = Duration::from_millis(timeout_ms) + self.at.slack;
            tokio::time::sleep(waited).await;
            return Err(engine_stuck(waited));
        }
        // `"status_once": "timeout"`: that status the first time, the entry as written after.
        if let Some(once) = entry
            .and_then(|e| e.get("status_once"))
            .and_then(Value::as_str)
        {
            if self.at.first_time(format!("once {cmd}")) {
                // `"once_extra"`: fields put beside the contract's in that reply.
                let mut value = json!({"id": null, "status": once, "session": session, "cmd": cmd, "rows": [], "raw": "", "duration_ms": 1, "error": "timed out; the session is closed"});
                if let Some(extra) = entry
                    .and_then(|e| e.get("once_extra"))
                    .and_then(Value::as_object)
                {
                    for (k, v) in extra {
                        value[k] = v.clone();
                    }
                }
                return reply(value);
            }
        }
        if flag("crash_once") && self.at.first_time(format!("crash {cmd}")) {
            self.state = Engine::Gone;
            return Err(engine_gone());
        }
        match entry {
            Some(entry) => reply(
                json!({"id": null, "status": entry["status"].as_str().unwrap_or("ok"), "session": session, "cmd": cmd, "rows": entry.get("rows").cloned().unwrap_or(json!([])), "raw": entry["raw"].as_str().unwrap_or(""), "duration_ms": 3, "error": entry.get("error").cloned().unwrap_or(Value::Null)}),
            ),
            None => reply(
                json!({"id": null, "status": "unsupported", "session": session, "cmd": cmd, "rows": [], "raw": "% Invalid input detected at '^' marker.", "duration_ms": 1, "error": "rejected by device"}),
            ),
        }
    }

    async fn switch(
        &mut self,
        session: &str,
        _kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SessionError> {
        // Which context was entered; `-` is the way back out.
        self.asked(format!("switch {}", name.unwrap_or("-")))?;
        reply(json!({"id": null, "status": "ok", "session": session, "context": name}))
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SessionError> {
        self.asked("close".into())?;
        reply(json!({"id": null, "status": "ok", "session": session}))
    }

    async fn quit(self) {}
}

fn auth() -> Auth {
    Auth {
        username: "reader".into(),
        password: "not-a-real-password-fixture".into(),
        enable: None,
        private_key: None,
    }
}

fn catalyst_script() -> serde_json::Value {
    json!({
        "show version": {"status": "ok", "raw": "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E7\ncisco WS-C2960X-24TS-L (APM86XXX) processor", "rows": [{"version": "15.2(7)E7", "hostname": "SW-A", "hardware": ["WS-C2960X-24TS-L"], "serial": ["FAKE0000001"]}]},
        "show ip protocols": {"status": "ok", "raw": "*** IP Routing is NSF aware ***\n\nRouting Protocol is \"ospf 1\"\n  Router ID 192.0.2.10", "rows": []},
        "show run | include ^ip routing|^router |^ip route |^vrf definition|^ip vrf |^interface Tunnel|^ip nat |^crypto |^ *ip .*policy |^mpls |^interface Port-channel|^ standby|^ vrrp|^ glbp": {"status": "ok", "raw": "ip routing\nvrf definition CUST-A\nrouter ospf 1\n", "rows": []},
        "show vrf": {"status": "ok", "raw": "  Name   Default RD   Protocols   Interfaces\n  CUST-A 65000:1      ipv4        Vl10\n", "rows": [{"name": "CUST-A", "default_rd": "65000:1", "protocols": "ipv4", "interfaces": ["Vl10"]}]},
        "show ip route vrf CUST-A": {"status": "ok", "raw": "S 0.0.0.0/0 via 192.0.2.1", "rows": [{"protocol": "S", "network": "0.0.0.0", "mask": "0", "nexthop_ip": ["192.0.2.1"]}]},
        "show ip arp vrf CUST-A": {"status": "ok", "raw": "Internet 192.0.2.1 0 0000.0000.0001 ARPA Vlan10", "rows": [{"ip_address": "192.0.2.1", "mac_address": "0000.0000.0001", "interface": "Vlan10", "age": "0"}]},
        "show running-config": {"status": "ok", "raw": "hostname SW-A\nenable secret 5 $1$FAKE$notreal\nsnmp-server community FAKE-COMMUNITY RO\nend", "rows": []},
        "show ip ospf neighbor": {"status": "ok", "raw": "Neighbor ID Pri State Dead Time Address Interface\n192.0.2.11 1 FULL/DR 00:00:35 192.0.2.11 Vlan10", "rows": [{"neighbor_id": "192.0.2.11", "priority": "1", "state": "FULL/DR", "dead_time": "00:00:35", "address": "192.0.2.11", "interface": "Vlan10"}]},
        "show cdp neighbors detail": {"status": "ok", "raw": "Device ID: SW-B", "rows": [{"neighbor_name": "SW-B", "local_interface": "Gi1/0/1", "neighbor_interface": "Gi1/0/24", "management_ip": "192.0.2.11", "platform": "cisco WS-C2960X", "capabilities": "Switch IGMP"}]}
    })
}

/// A capability probe whose reply no parser could make rows of still sets
/// its flags: they are read from the reply's text, which arrived whole.
/// Without them the commands the flags gate were silently left out.
#[tokio::test]
async fn a_probe_whose_rows_could_not_be_read_still_sets_its_flags() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show ip protocols"]["status"] = json!("parse_error");
    script["show ip protocols"]["error"] = json!("textfsm: State Error raised. Rule Line: 12.");
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        ..Default::default()
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    let probe = run
        .probes
        .iter()
        .find(|p| p.id == "show_ip_protocols")
        .unwrap();
    assert_eq!(probe.outcome.status, "parse_error");
    assert_eq!(probe.flags_set, vec!["ospf", "routing"]);
    let cmds: Vec<&str> = run.results.iter().map(|r| r.step.cmd.as_str()).collect();
    assert!(cmds.contains(&"show ip ospf neighbor"), "{cmds:?}");
}

#[tokio::test]
async fn a_catalyst_is_recognised_probed_planned_and_run_light_first() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(run.identified_by.as_deref(), Some("show version"));
    assert_eq!(run.role.as_deref(), Some("switch"));
    // The probe answered OSPF, so routing and ospf are on and the ospf command ran.
    assert!(
        run.caps.contains(&"ospf".to_string()) && run.caps.contains(&"routing".to_string()),
        "{:?}",
        run.caps
    );
    let probe = run
        .probes
        .iter()
        .find(|p| p.id == "show_ip_protocols")
        .unwrap();
    assert_eq!(probe.flags_set, vec!["ospf", "routing"]);
    let cmds: Vec<&str> = run.results.iter().map(|r| r.step.cmd.as_str()).collect();
    assert!(cmds.contains(&"show ip ospf neighbor"), "{cmds:?}");
    assert!(cmds.contains(&"show cdp neighbors detail"));
    // BGP was never set, so its command was skipped and says why.
    let plan = run.plan.as_ref().unwrap();
    assert!(
        plan.skipped
            .iter()
            .any(|s| s.cmd == "show bgp all summary" && s.reason.contains("cap.bgp")),
        "{:?}",
        plan.skipped
    );
    // Light before heavy: the running-config (heavy) comes after every light command.
    let heavy_at = cmds
        .iter()
        .position(|c| *c == "show running-config")
        .unwrap();
    let light_after = run.results[heavy_at..]
        .iter()
        .filter(|r| r.step.weight == corelens_catalog::Weight::Light && r.step.context.is_none())
        .count();
    assert_eq!(
        light_after, 0,
        "a light command ran after the heavy configuration: {cmds:?}"
    );
    // The VRF the first pass found expanded the second pass.
    assert!(cmds.contains(&"show ip route vrf CUST-A"), "{cmds:?}");
    assert!(cmds.contains(&"show ip arp vrf CUST-A"), "{cmds:?}");
    // The configuration came back scrubbed.
    let cfg = run
        .results
        .iter()
        .find(|r| r.step.cmd == "show running-config")
        .unwrap();
    assert!(
        !cfg.outcome.raw.contains("FAKE-COMMUNITY") && !cfg.outcome.raw.contains("$1$FAKE"),
        "{}",
        cfg.outcome.raw
    );
    // The type digit stays (it says what kind of hash was there); the hash does not.
    assert!(
        cfg.outcome
            .raw
            .contains("enable secret 5 <removed-by-corelens>"),
        "{}",
        cfg.outcome.raw
    );
    // A command the script does not know is unsupported, not fatal.
    let unsupported = run
        .results
        .iter()
        .filter(|r| r.outcome.status == "unsupported")
        .count();
    assert!(unsupported > 0);
    session.quit().await;
}

#[tokio::test]
async fn a_fortigate_with_vdoms_runs_its_vdom_commands_inside_each_one() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let script = json!({
        "get system status": {"status": "ok", "raw": "Version: FortiGate-60F v7.2.8,build1639,240208 (GA.M)\nVirtual domain configuration: multiple\nCurrent HA mode: standalone", "rows": []},
        "get system interface physical": {"status": "ok", "raw": "==[port1]\n", "rows": [{"interface": "port1", "ip": "192.0.2.1", "mask": "255.255.255.0", "status": "up"}]},
        "get router info routing-table all": {"status": "ok", "raw": "S* 0.0.0.0/0 [10/0] via 192.0.2.254, port1", "rows": [{"protocol": "S", "network": "0.0.0.0/0", "nexthop_ip": "192.0.2.254", "interface": "port1"}]}
    });
    let loc = scripted(&script, r#"["root","dmz"]"#);
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.1".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("fortios"));
    assert_eq!(run.context_kind.as_deref(), Some("vdom"));
    assert_eq!(run.contexts, vec!["root", "dmz"]);
    assert!(run.caps.contains(&"vdom".to_string()));
    let per_vdom: Vec<(&str, &str)> = run
        .results
        .iter()
        .filter_map(|r| {
            r.step
                .context
                .as_ref()
                .map(|c| (c.1.as_str(), r.step.cmd.as_str()))
        })
        .collect();
    assert!(
        per_vdom.contains(&("root", "get router info routing-table all")),
        "{per_vdom:?}"
    );
    assert!(
        per_vdom.contains(&("dmz", "get router info routing-table all")),
        "{per_vdom:?}"
    );
    let global: Vec<&str> = run
        .results
        .iter()
        .filter(|r| r.step.scope.as_deref() == Some("global"))
        .map(|r| r.step.cmd.as_str())
        .collect();
    assert!(
        global.contains(&"get system interface physical"),
        "{global:?}"
    );
    session.quit().await;
}

/// A FortiGate lists its NICs in one reply and is then asked about each by
/// name: every NIC's MAC becomes an interface row under that name. The
/// names are words in a command, never a VDOM to enter (one NIC here has a
/// VDOM's name), a name the device refuses costs only itself, and a
/// refusal on the last run does not stop the others being asked.
#[tokio::test]
async fn a_fortigate_s_nics_are_listed_and_each_is_asked_for_its_mac() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let nic = |mac: &str| {
        format!("Description         :FortiASIC NP6XLITE Adapter\nDriver Name         :FortiASIC NP6XLITE Driver\nBoard               :60F\nlif id              :4\nCurrent_HWaddr       {mac}\nPermanent_HWaddr     {mac}\n========== Link Status ==========\nAdmin               :up\nnetdev status       :up\nSpeed               :1000\nDuplex              :Full\nlink_status         :Up\n============ Counters ===========\nRx Pkts             :1234\n")
    };
    let script = json!({
        "get system status": {"status": "ok", "raw": "Version: FortiGate-60F v7.6.4,build3596,250820 (GA.M)\nVirtual domain configuration: multiple\nCurrent HA mode: standalone", "rows": []},
        "get hardware nic": {"status": "ok", "raw": "The following NICs are available:\n\tdmz\n\tinternal1\n\twan1\n", "rows": []},
        "get hardware nic dmz": {"status": "ok", "raw": nic("02:5e:00:00:00:01"), "rows": []},
        "get hardware nic wan1": {"status": "ok", "raw": nic("02:5e:00:00:00:03"), "rows": []}
    });
    let loc = scripted(&script, r#"["root","dmz"]"#);
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.1".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(
        run.log
            .iter()
            .any(|l| l == "nic names listed: dmz, internal1, wan1"),
        "{:?}",
        run.log
    );
    let per_nic: Vec<&corelens_collect::run::StepResult> = run
        .results
        .iter()
        .filter(|r| r.step.id == "get_hardware_nic_each")
        .collect();
    let asked: Vec<(&str, &str)> = per_nic
        .iter()
        .map(|r| (r.step.cmd.as_str(), r.outcome.status.as_str()))
        .collect();
    assert_eq!(
        asked,
        [
            ("get hardware nic dmz", "ok"),
            ("get hardware nic internal1", "unsupported"),
            ("get hardware nic wan1", "ok"),
        ]
    );
    // Each answer is that NIC's interface row, named as it was asked.
    let stored: Vec<(String, String)> = per_nic
        .iter()
        .flat_map(|r| corelens_collect::tables::rows_for_step(&r.step, &r.outcome.rows))
        .filter(|n| n.table == "interface")
        .map(|n| (n.columns["name"].clone(), n.columns["mac"].clone()))
        .collect();
    assert_eq!(
        stored,
        [
            ("dmz".to_string(), "02:5e:00:00:00:01".to_string()),
            ("wan1".to_string(), "02:5e:00:00:00:03".to_string()),
        ]
    );
    // Asked in the global context every time: the NIC called `dmz` did
    // not take the session into the VDOM called `dmz`.
    let asked_in = |requests: &[String]| -> Vec<(String, String)> {
        let mut context = String::from("-");
        let mut out = Vec::new();
        for line in requests {
            if let Some(name) = line.strip_prefix("switch ") {
                context = name.to_string();
            } else if let Some(cmd) = line.strip_prefix("run get hardware nic") {
                out.push((cmd.trim().to_string(), context.clone()));
            }
        }
        out
    };
    let global = |name: &str| (name.to_string(), "global".to_string());
    assert_eq!(
        asked_in(&loc.requests()),
        [
            global(""),
            global("dmz"),
            global("internal1"),
            global("wan1")
        ]
    );
    session.quit().await;

    // The next run: the step was refused for one name last time, and
    // every name the device lists is asked again all the same.
    let loc = scripted(&script, r#"["root","dmz"]"#);
    let mut session = loc.session();
    let options = RunOptions {
        known_unsupported: [(
            "192.0.2.1".to_string(),
            ["get_hardware_nic_each".to_string()].into_iter().collect(),
        )]
        .into_iter()
        .collect(),
        ..RunOptions::default()
    };
    let again = collect_device(&mut session, &catalogs, &target, &auth(), &options, &Quiet).await;
    assert_eq!(again.failure, None, "{:?}", again.log);
    assert_eq!(
        asked_in(&loc.requests()),
        [
            global(""),
            global("dmz"),
            global("internal1"),
            global("wan1")
        ]
    );
    session.quit().await;
}

/// A live check on a hop in a VDOM is asked inside that VDOM — the
/// switch comes before the first command, and the session goes back after.
#[tokio::test]
async fn a_live_check_asks_inside_the_hops_vdom() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let fortios = catalogs.iter().find(|c| c.os == "fortios").unwrap();
    let script = json!({"get router info routing-table details 203.0.113.5": {"status": "ok", "raw": "Routing table for VRF=0\nRouting entry for 203.0.113.0/24\n  Known via \"static\", distance 10, metric 0, best\n  * vrf 0 192.0.2.254, via port1\n", "rows": []}});
    let loc = scripted(&script, r#"["root","dmz"]"#);
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.1".into(),
        port: 22,
        os_hint: Some("fortios".into()),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let vars: std::collections::BTreeMap<String, String> = [
        ("dst", "203.0.113.5"),
        ("src", "192.0.2.10"),
        ("vrf", "default"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let before = loc.requests().len();
    let run = corelens_collect::live::ask(
        &mut session,
        fortios,
        &target,
        &auth(),
        &RunOptions::default(),
        &vars,
        Some(("vdom".into(), "dmz".into())),
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(
        run.log.iter().any(|l| l == "asked inside vdom dmz"),
        "{:?}",
        run.log
    );
    let ops: Vec<String> = loc.requests()[before..].to_vec();
    let first_switch = ops
        .iter()
        .position(|o| o.starts_with("switch "))
        .expect("a switch");
    let first_run = ops
        .iter()
        .position(|o| o.starts_with("run "))
        .expect("a run");
    assert!(first_switch < first_run, "{ops:?}");
    assert_eq!(
        ops.iter()
            .filter(|o| o.starts_with("switch "))
            .cloned()
            .collect::<Vec<_>>(),
        ["switch dmz", "switch -"],
        "in, then back out: {ops:?}"
    );
    let answer = run
        .answers
        .iter()
        .find(|a| a.command == "get router info routing-table details 203.0.113.5")
        .unwrap();
    assert!(answer.raw.contains("192.0.2.254"));
    session.quit().await;
}

/// A Proxmox host, recognised by `ip -j link`, flagged by
/// `pveversion`, read through Corelens's readers. JSON in the shapes of
/// iproute2's and lldpd's documentation, not captured.
#[tokio::test]
async fn a_proxmox_host_is_recognised_and_read_through_its_readers() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let addr = r#"[{"ifindex":2,"ifname":"vmbr0","operstate":"UP","mtu":1500,"link_type":"ether","address":"00:00:00:00:00:10","addr_info":[{"family":"inet","local":"192.0.2.40","prefixlen":24,"scope":"global"}]}]"#;
    let lldp = r#"{"lldp":{"interface":{"eno1":{"chassis":{"SW1":{"id":{"type":"mac","value":"00:00:00:00:00:20"},"mgmt-ip":"192.0.2.1"}},"port":{"id":{"type":"ifname","value":"Gi1/0/5"}}}}}}"#;
    let script = json!({
        "ip -j link": {"status": "ok", "raw": "[{\"ifindex\":2,\"ifname\":\"vmbr0\"}]", "rows": []},
        "pveversion": {"status": "ok", "raw": "pve-manager/8.2.2/9355359cd7afbae4 (running kernel: 6.8.4-2-pve)", "rows": []},
        "ip -j addr": {"status": "ok", "raw": addr, "rows": []},
        "lldpcli show neighbors -f json": {"status": "ok", "raw": lldp, "rows": []},
        "ip -j neigh": {"status": "ok", "raw": "[]", "rows": [{"dst": "192.0.2.1", "dev": "vmbr0", "lladdr": "00:00:00:00:00:20", "state": ["REACHABLE"]}]}
    });
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.40".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("hosts"));
    assert_eq!(run.identified_by.as_deref(), Some("ip -j link"));
    assert_eq!(run.role.as_deref(), Some("host"));
    assert!(run.caps.contains(&"proxmox".to_string()), "{:?}", run.caps);
    let by = |id: &str| {
        run.results
            .iter()
            .find(|r| r.step.id == id)
            .unwrap_or_else(|| panic!("{id} not run"))
    };
    let a = by("ip_j_addr");
    assert_eq!(
        a.outcome.engine.as_deref(),
        Some("rust"),
        "read by Corelens's reader, whatever the session sent"
    );
    assert_eq!(a.outcome.rows[1]["ip_address"], "192.0.2.40");
    let n = by("lldpcli_show_neighbors_f_json");
    assert_eq!(
        (
            n.outcome.rows[0]["neighbor_name"].as_str(),
            n.outcome.rows[0]["neighbor_interface"].as_str()
        ),
        (Some("SW1"), Some("Gi1/0/5"))
    );
    // What is normalised from them is what P2 and P3 read.
    let tables = corelens_collect::tables::normalise_all(&a.step.feeds, &a.outcome.rows);
    assert!(tables.iter().any(|t| t.table == "ip_address"
        && t.columns.get("ip").map(String::as_str) == Some("192.0.2.40")
        && t.columns.get("prefixlen").map(String::as_str) == Some("24")));
    assert!(tables.iter().any(|t| t.table == "interface"
        && t.columns.get("mac").map(String::as_str) == Some("00:00:00:00:00:10")));
    session.quit().await;
}

#[tokio::test]
async fn a_wrong_password_ends_the_run_at_once_with_no_second_try() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let bad = Auth {
        username: "reader".into(),
        password: "wrong-password-fixture".into(),
        enable: None,
        private_key: None,
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &bad,
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("auth"));
    assert!(run.results.is_empty() && run.probes.is_empty());
    session.quit().await;
}

#[tokio::test]
async fn an_os_hint_skips_the_fingerprint_and_an_unknown_device_says_so() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        role_override: Some("router".into()),
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None);
    assert_eq!(run.role.as_deref(), Some("router"));
    assert!(run
        .results
        .iter()
        .all(|r| r.step.weight == corelens_catalog::Weight::Light));
    assert!(!run
        .results
        .iter()
        .any(|r| r.step.cmd == "show running-config"));

    let unknown = scripted(
        &json!({"show version": {"status": "ok", "raw": "Welcome to NoSuchOS 1.0", "rows": []}}),
        "[]",
    );
    let mut session2 = unknown.session();
    let run2 = collect_device(
        &mut session2,
        &catalogs,
        &Target {
            host: "192.0.2.99".into(),
            port: 22,
            os_hint: None,
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        },
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run2.failure.as_deref(), Some("unrecognised"));
    session.quit().await;
    session2.quit().await;
}

/// With the template engine given, a template's reply is read in Rust:
/// the session is asked to carry the command and read nothing, and the
/// rows kept are the template's, whatever rows the session sent beside
/// the reply.
#[tokio::test]
async fn a_template_s_reply_is_read_in_rust_whatever_rows_the_session_sent() {
    use corelens_catalog::textfsm::Engine;
    let engine = std::sync::Arc::new(Engine::new(repo().join("resources/templates/ntc")));
    let mut script = catalyst_script();
    // The session sends rows of its own, and they are wrong.
    script["show inventory"] = json!({"status": "ok", "raw": "NAME: \"1\", DESCR: \"WS-C2960X-24TS-L\"\nPID: WS-C2960X-24TS-L  , VID: V05  , SN: FAKE0000001\n", "rows": [{"name": "1", "descr": "WRONG", "pid": "WS-C2960X-24TS-L", "vid": "V05", "sn": "FAKE0000001"}]});
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions {
            engine: Some(engine),
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    let inv = run
        .results
        .iter()
        .find(|r| r.step.cmd == "show inventory")
        .unwrap()
        .outcome
        .clone();
    assert_eq!(inv.engine.as_deref(), Some("rust"));
    assert_eq!(
        inv.rows[0]["descr"], "WS-C2960X-24TS-L",
        "the template's rows, not the ones the session sent"
    );
    assert_eq!(
        loc.parser_asked("show inventory").as_deref(),
        Some("none"),
        "the session is asked to read nothing"
    );
    session.quit().await;
}

/// An engine that goes away under a command ends its device at once, is
/// replaced, and the run goes on — the next device is still collected.
#[tokio::test]
async fn an_engine_that_goes_on_one_device_is_replaced_and_the_next_device_is_still_collected() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show cdp neighbors detail"]["crash_once"] = json!(true);
    let mut slot = SessionSlot::new(scripted(&script, "[]"));
    let never = tokio_util::sync::CancellationToken::new();
    let target = |h: &str| Target {
        host: h.into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let first = slot
        .collect(
            &catalogs,
            &target("192.0.2.10"),
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .expect("not cancelled");
    assert_eq!(
        first.failure.as_deref(),
        Some(ENGINE_FAILED),
        "{:?}",
        first.log
    );
    // Not waited on: the device ended because the engine was seen to go,
    // not because a wait on it ran out.
    let gone = engine_gone().to_string();
    assert!(
        first.log.contains(&gone),
        "the device ends on the engine going: {:?}",
        first.log
    );
    assert!(
        !first
            .log
            .iter()
            .any(|l| l.contains("did not answer within")),
        "an engine that went is not waited on: {:?}",
        first.log
    );
    let second = slot
        .collect(
            &catalogs,
            &target("192.0.2.11"),
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .expect("not cancelled");
    assert_eq!(
        second.failure, None,
        "the next device gets a fresh engine: {:?}",
        second.log
    );
    assert!(second
        .results
        .iter()
        .any(|r| r.step.cmd == "show cdp neighbors detail" && r.outcome.status == "ok"));
    slot.quit().await;
}

/// Stop ends the device in progress at once, whatever it is waiting on,
/// and the device is handed back with what it had answered by then: what
/// it is, its probes, its plan and every command it had answered, ended
/// as stopped and not as failed.
#[tokio::test]
async fn stop_ends_a_device_stuck_on_a_command_at_once_and_keeps_what_it_had_answered() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show cdp neighbors detail"]["stall"] = json!(true);
    let loc = scripted(&script, "[]");
    let mut slot = SessionSlot::new(loc.clone());
    let stop = tokio_util::sync::CancellationToken::new();
    let stopper = stop.clone();
    // Stop is pressed once the device is stuck on the command, which the
    // scripted session says. The limit is only so a command never reached
    // fails.
    let stuck = loc.clone();
    let pressed = tokio::spawn(async move {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while stuck.stalled().is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "the device never reached the stuck command"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        stopper.cancel();
    });
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let out = slot
        .collect(
            &catalogs,
            &target,
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &stop,
        )
        .await;
    pressed.await.unwrap();
    // Ended by Stop, not by the stuck command's own wait running out: that
    // would have ended the device with a report, failed as its engine's. A
    // command with the catalog's timeout and the slack is not given up on
    // for over a minute, so nothing but Stop can have ended it here.
    let out = out.expect("a device the run was stopped on is handed back");
    assert_eq!(out.failure.as_deref(), Some(STOPPED), "{:?}", out.log);
    assert_eq!(out.host, "192.0.2.10");
    assert_eq!(out.os.as_deref(), Some("cisco_ios"), "{:?}", out.log);
    assert_eq!(out.role.as_deref(), Some("switch"), "{:?}", out.log);
    assert!(
        out.probes.iter().any(|p| p.id == "show_ip_protocols"),
        "its probes are kept: {:?}",
        out.log
    );
    assert!(out.plan.is_some(), "its plan is kept: {:?}", out.log);
    // Every command the engine answered before the stuck one is kept, and
    // the stuck one, which never answered, is not among them.
    let kept: Vec<&str> = out.results.iter().map(|r| r.step.cmd.as_str()).collect();
    assert!(
        !kept.is_empty() && !kept.contains(&"show cdp neighbors detail"),
        "{kept:?}"
    );
    let planned = &out.plan.as_ref().unwrap().steps;
    let before_stuck = planned
        .iter()
        .position(|s| s.cmd == "show cdp neighbors detail")
        .expect("the stuck command is in the plan");
    // By step: a command asked in its other form is still its step.
    assert_eq!(
        out.results
            .iter()
            .map(|r| r.step.id.as_str())
            .collect::<Vec<_>>(),
        planned[..before_stuck]
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        "every step before the stuck command, in the plan's order"
    );
    assert!(
        out.log
            .last()
            .is_some_and(|l| l.contains("the run was stopped")),
        "{:?}",
        out.log
    );
    // And nothing is waited on afterwards: the stuck engine is asked
    // nothing more (no close), so there is no answer to wait for.
    let asked = loc.requests();
    assert_eq!(
        asked.last().map(String::as_str),
        Some("run show cdp neighbors detail"),
        "the stuck engine was asked something after Stop: {asked:?}"
    );
    slot.quit().await;
}

/// The waits a shipped run uses. Tests shorten them to make a stall quick
/// to see; nothing shipped may.
#[test]
fn the_shipped_waits_are_the_production_ones() {
    use corelens_collect::run::PROBE_MS;
    assert_eq!(
        PROBE_MS, 20_000,
        "a fingerprint or capability probe may take 20 s"
    );
    assert_eq!(RunOptions::default().probe_ms, PROBE_MS);
}

/// A probe whose engine is stuck on it is not followed by a wait on a
/// close the stuck engine cannot answer: the device ends when the engine
/// is given up on, the probe's own wait and the slack past it. Both are
/// shortened here, a second each, so the stall is seen in seconds.
///
/// Shown by what was waited on rather than by a clock: the wait that ran
/// out is the probe's plus the slack, and the stuck engine was asked
/// nothing after the probe, so there was nothing else to wait on.
#[tokio::test]
async fn a_stuck_fingerprint_probe_is_not_followed_by_a_close_wait() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show version"]["stall"] = json!(true);
    let slack = std::time::Duration::from_secs(1);
    let loc = Scripted {
        slack,
        ..scripted(&script, "[]")
    };
    let mut session = loc.session();
    let options = RunOptions {
        probe_ms: 1_000,
        ..RunOptions::default()
    };
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(&mut session, &catalogs, &target, &auth(), &options, &Quiet).await;
    assert_eq!(run.failure.as_deref(), Some(ENGINE_FAILED));
    let waited =
        engine_stuck(std::time::Duration::from_millis(options.probe_ms) + slack).to_string();
    assert_eq!(
        run.log.last(),
        Some(&waited),
        "the device ends on the probe's own wait and the slack: {:?}",
        run.log
    );
    let asked = loc.requests();
    assert_eq!(
        asked.last().map(String::as_str),
        Some("run show version"),
        "nothing is asked of an engine stuck on the probe: {asked:?}"
    );
}

/// An engine that cannot be started ends the run, rather than
/// being tried again for every device still queued.
#[tokio::test]
async fn an_engine_that_cannot_start_is_the_runs_end() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = Scripted {
        starts: false,
        ..scripted(&catalyst_script(), "[]")
    };
    let mut slot = SessionSlot::new(loc.clone());
    let never = tokio_util::sync::CancellationToken::new();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = slot
        .collect(
            &catalogs,
            &target,
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .expect("a run, failed");
    assert_eq!(run.failure.as_deref(), Some(ENGINE_FAILED));
    assert!(
        run.log.iter().any(|l| l.contains("could not be started")),
        "{:?}",
        run.log
    );
    assert!(slot.lost(), "the slot says the engine is gone for good");
    assert!(loc.requests().is_empty(), "nothing was asked of it");
    slot.quit().await;
}

/// A command that times out takes the device's SSH session with it. One
/// slow command does not cost the device every command after it: the
/// session is opened again, once, the rest are asked, and the one that
/// timed out is not asked again. The engine is not the one at fault, so the
/// next device still uses it.
#[tokio::test]
async fn a_timed_out_command_is_not_asked_again_and_the_rest_are_asked_on_a_new_session() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show cdp neighbors detail"]["status_once"] = json!("timeout");
    let mut slot = SessionSlot::new(scripted(&script, "[]"));
    let never = tokio_util::sync::CancellationToken::new();
    let target = |h: &str| Target {
        host: h.into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let first = slot
        .collect(
            &catalogs,
            &target("192.0.2.10"),
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .unwrap();
    let asked = |cmd: &str| first.results.iter().filter(|r| r.step.cmd == cmd).count();
    assert_eq!(first.failure, None, "{:?}", first.log);
    assert!(asked("show version") > 0, "what came before it stands");
    assert_eq!(
        asked("show cdp neighbors detail"),
        1,
        "the slow command is asked once"
    );
    assert!(
        first
            .results
            .iter()
            .any(|r| r.step.cmd == "show cdp neighbors detail" && r.outcome.status == "timeout"),
        "and recorded as timed out"
    );
    assert!(
        first
            .results
            .iter()
            .any(|r| r.step.cmd == "show running-config" && r.outcome.status == "ok"),
        "what comes after it is asked on the new session: {:?}",
        first
            .results
            .iter()
            .map(|r| &r.step.cmd)
            .collect::<Vec<_>>()
    );
    assert!(
        first.log.iter().any(|l| l.contains("opening it again")),
        "the log says the session was opened again: {:?}",
        first.log
    );
    assert!(!slot.lost());
    let second = slot
        .collect(
            &catalogs,
            &target("192.0.2.11"),
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .unwrap();
    assert_eq!(second.failure, None, "{:?}", second.log);
    slot.quit().await;
}

/// A second command timing out on the session opened again ends the
/// device there, as `timeout`, with what it had: a device that keeps
/// stalling is not reconnected to without end.
#[tokio::test]
async fn a_second_timed_out_command_ends_the_device() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show cdp neighbors detail"]["status_once"] = json!("timeout");
    script["show running-config"]["status_once"] = json!("timeout");
    let mut slot = SessionSlot::new(scripted(&script, "[]"));
    let never = tokio_util::sync::CancellationToken::new();
    let run = slot
        .collect(
            &catalogs,
            &Target {
                host: "192.0.2.10".into(),
                port: 22,
                os_hint: None,
                role_override: None,
                known_host_key: None,
                transport: Default::default(),
                via: Vec::new(),
            },
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .unwrap();
    assert_eq!(run.failure.as_deref(), Some("timeout"), "{:?}", run.log);
    assert_eq!(
        run.log
            .iter()
            .filter(|l| l.contains("opening it again"))
            .count(),
        1,
        "opened again once: {:?}",
        run.log
    );
    assert!(run.results.iter().any(|r| r.step.cmd == "show version"));
    slot.quit().await;
}

/// A connection found dead mid-command takes the session with it as a
/// timeout does: the session is opened again, once, the rest are asked on
/// it, and the log says the connection was lost, not that it timed out.
/// Without this every command after it would be asked of a dead session.
#[tokio::test]
async fn a_lost_connection_is_opened_again_once_and_the_rest_are_asked() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show cdp neighbors detail"]["status_once"] = json!("error");
    script["show cdp neighbors detail"]["once_extra"] = json!({
        "error": "connection lost: 192.0.2.10 closed the session during \"show cdp neighbors detail\"",
        "session_closed": true
    });
    let mut slot = SessionSlot::new(scripted(&script, "[]"));
    let never = tokio_util::sync::CancellationToken::new();
    let run = slot
        .collect(
            &catalogs,
            &Target {
                host: "192.0.2.10".into(),
                port: 22,
                os_hint: None,
                role_override: None,
                known_host_key: None,
                transport: Default::default(),
                via: Vec::new(),
            },
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .unwrap();
    assert_eq!(run.failure, None, "{:?}", run.log);
    let reopened: Vec<&String> = run
        .log
        .iter()
        .filter(|l| l.contains("opening it again"))
        .collect();
    assert_eq!(reopened.len(), 1, "{:?}", run.log);
    assert!(
        reopened[0].contains("lost the connection") && !reopened[0].contains("timed out"),
        "{:?}",
        reopened
    );
    assert_eq!(
        run.results
            .iter()
            .filter(|r| r.step.cmd == "show cdp neighbors detail")
            .count(),
        1,
        "the command that lost the connection is asked once"
    );
    assert!(
        run.results
            .iter()
            .any(|r| r.step.cmd == "show running-config" && r.outcome.status == "ok"),
        "what comes after it is asked on the new session: {:?}",
        run.results.iter().map(|r| &r.step.cmd).collect::<Vec<_>>()
    );
    slot.quit().await;
}

/// A second lost connection on the session opened again ends the device,
/// said as a lost connection rather than a timeout.
#[tokio::test]
async fn a_second_lost_connection_ends_the_device_as_one() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    for cmd in ["show cdp neighbors detail", "show running-config"] {
        script[cmd]["status_once"] = json!("error");
        script[cmd]["once_extra"] = json!({"error": "connection lost", "session_closed": true});
    }
    let mut slot = SessionSlot::new(scripted(&script, "[]"));
    let never = tokio_util::sync::CancellationToken::new();
    let run = slot
        .collect(
            &catalogs,
            &Target {
                host: "192.0.2.10".into(),
                port: 22,
                os_hint: None,
                role_override: None,
                known_host_key: None,
                transport: Default::default(),
                via: Vec::new(),
            },
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .unwrap();
    assert_eq!(run.failure.as_deref(), Some("connection"), "{:?}", run.log);
    assert!(
        run.log
            .iter()
            .any(|l| l == "the device's connection was lost"),
        "{:?}",
        run.log
    );
    slot.quit().await;
}

/// A command that timed out on a session the engine found still answering
/// (`session_kept`): the session is not opened again, the commands after
/// it are asked on it, and the log says so.
#[tokio::test]
async fn a_timed_out_command_on_a_session_kept_open_is_followed_on_the_same_session() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show cdp neighbors detail"]["status_once"] = json!("timeout");
    script["show cdp neighbors detail"]["once_extra"] = json!({"session_kept": true});
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &Target {
            host: "192.0.2.10".into(),
            port: 22,
            os_hint: None,
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        },
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    let asked = loc.requests();
    let slow = asked
        .iter()
        .position(|r| r == "run show cdp neighbors detail")
        .expect("the slow command is asked");
    assert!(
        !asked[slow..].iter().any(|r| r == "open"),
        "no session is opened after it: {asked:?}"
    );
    assert_eq!(
        asked
            .iter()
            .filter(|r| *r == "run show cdp neighbors detail")
            .count(),
        1,
        "the slow command is asked once"
    );
    assert!(
        run.results
            .iter()
            .any(|r| r.step.cmd == "show running-config" && r.outcome.status == "ok"),
        "what comes after it is asked: {:?}",
        run.log
    );
    assert!(
        run.log.iter().any(|l| l
            == "`show cdp neighbors detail`: timed out, but its prompt came back after a line end, so the session was kept"),
        "{:?}",
        run.log
    );
    assert!(!run.log.iter().any(|l| l.contains("opening it again")));
    session.quit().await;
}

/// A command that timed out on a session kept open is not asked again in
/// its other form: the other form is for a reply that read to nothing, not
/// for one that never came.
#[tokio::test]
async fn a_timed_out_command_is_not_asked_again_in_its_other_form() {
    let system = "                   operational          applied\n-----------------  -------------------  -----------------\nhostname           leaf-b02             leaf-b02\nproduct-name       Cumulus Linux\n";
    let script = json!({
        "nv show system": {"status": "ok", "raw": system, "rows": []},
        "nv show platform -o json": {
            "status": "ok", "raw": "{}", "rows": [],
            "status_once": "timeout", "once_extra": {"session_kept": true}
        },
        "nv show platform": {"status": "ok", "raw": "", "rows": []}
    });
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &Target {
            host: "198.51.100.12".into(),
            port: 22,
            os_hint: None,
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        },
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.os.as_deref(), Some("cumulus_nvue"), "{:?}", run.log);
    let asked = loc.requests();
    assert!(
        asked.iter().any(|r| r == "run nv show platform -o json"),
        "{asked:?}"
    );
    assert!(
        !asked.iter().any(|r| r == "run nv show platform"),
        "{asked:?}"
    );
    session.quit().await;
}

/// Where an engine says a command that timed out was stuck, the outcome
/// keeps it and the run's log says it in one line, without the reply's end.
#[tokio::test]
async fn where_a_timed_out_command_was_stuck_is_kept_and_logged() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut script = catalyst_script();
    script["show cdp neighbors detail"]["status_once"] = json!("timeout");
    script["show cdp neighbors detail"]["once_extra"] = json!({
        "stall": {"phase": "echo", "bytes": 0, "quiet_ms": 30000, "tail": "SW-A#"}
    });
    let mut slot = SessionSlot::new(scripted(&script, "[]"));
    let never = tokio_util::sync::CancellationToken::new();
    let run = slot
        .collect(
            &catalogs,
            &Target {
                host: "192.0.2.10".into(),
                port: 22,
                os_hint: None,
                role_override: None,
                known_host_key: None,
                transport: Default::default(),
                via: Vec::new(),
            },
            &auth(),
            &RunOptions::default(),
            &Quiet,
            &never,
        )
        .await
        .unwrap();
    let stuck = run
        .results
        .iter()
        .find(|r| r.step.cmd == "show cdp neighbors detail")
        .expect("the command is recorded");
    assert_eq!(stuck.outcome.status, "timeout");
    let stall = stuck.outcome.stall.as_ref().expect("the stall is kept");
    assert_eq!(
        (
            stall.phase.as_str(),
            stall.bytes,
            stall.quiet_ms,
            stall.tail.as_str()
        ),
        ("echo", 0, 30000, "SW-A#")
    );
    assert!(
        run.log.iter().any(|l| l
            == "`show cdp neighbors detail`: waited for the command's echo; 0 bytes arrived, then nothing for 30000 ms"),
        "{:?}",
        run.log
    );
    assert!(
        !run.log.iter().any(|l| l.contains("SW-A#")),
        "{:?}",
        run.log
    );
    slot.quit().await;
}

/// A command the host refused on its last run is not asked again —
/// the step is logged as skipped and never reaches the session.
#[tokio::test]
async fn a_command_refused_last_time_is_not_asked_again() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let mut known = std::collections::BTreeMap::new();
    known.insert(
        "192.0.2.10".to_string(),
        ["show_version".to_string()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
    );
    let options = RunOptions {
        light_only: true,
        known_unsupported: known,
        ..Default::default()
    };
    let run = collect_device(&mut session, &catalogs, &target, &auth(), &options, &Quiet).await;
    let skipped: Vec<&corelens_collect::run::StepResult> = run
        .results
        .iter()
        .filter(|r| r.outcome.status == "skipped")
        .collect();
    assert_eq!(
        skipped.len(),
        1,
        "{:?}",
        run.results
            .iter()
            .map(|r| (r.step.id.clone(), r.outcome.status.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(skipped[0].step.id, "show_version");
    assert!(skipped[0]
        .outcome
        .error
        .as_deref()
        .unwrap_or("")
        .contains("refused on the last run"));
    assert!(run.log.iter().any(|l| l.contains("not asked again")));
    // Everything else was still asked.
    assert!(run.results.iter().any(|r| r.outcome.status == "ok"));
    session.quit().await;
}

/// A device that answers telnet and nothing on SSH is reached over
/// telnet when the policy allows it, on port 23, and not otherwise.
#[tokio::test]
async fn telnet_is_tried_after_ssh_only_when_the_policy_says_so() {
    use corelens_collect::run::Transport;
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let ssh_only = Target {
        host: "192.0.2.23".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        role_override: None,
        known_host_key: None,
        transport: Transport::Ssh,
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &ssh_only,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    // Nothing answered on the port: said as that, not as a command that
    // timed out.
    assert_eq!(run.failure.as_deref(), Some("no_answer"));
    let then_telnet = Target {
        transport: Transport::SshThenTelnet,
        ..ssh_only.clone()
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &then_telnet,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(
        run.log
            .iter()
            .any(|l| l.contains("trying telnet on port 23")),
        "{:?}",
        run.log
    );
    let telnet = Target {
        transport: Transport::Telnet,
        ..ssh_only.clone()
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &telnet,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None);
    assert!(
        run.log.iter().any(|l| l.contains("over telnet, port 23")),
        "{:?}",
        run.log
    );
    // A password rejected over SSH is never retried over telnet.
    let bad = Auth {
        username: "reader".into(),
        password: "wrong-password-fixture".into(),
        enable: None,
        private_key: None,
    };
    let refused = Target {
        host: "192.0.2.10".into(),
        transport: Transport::SshThenTelnet,
        ..ssh_only.clone()
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &refused,
        &bad,
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("auth"));
    assert!(
        !run.log.iter().any(|l| l.contains("telnet")),
        "{:?}",
        run.log
    );
    session.quit().await;
}

/// An SN2010 on Cumulus 5, collected by
/// the Corelens collector from real captures. It refuses every other
/// fingerprint probe; `nv show system` names it. Each NVUE command is sent
/// as `-o json` first; where the script answers JSON the JSON is read, and
/// where it refuses (or answers JSON this cannot read) the catalog's
/// `fallback` — the captured table — is asked and read instead.
#[tokio::test]
async fn a_cumulus_5_switch_is_collected_through_nvue_json_and_its_tables() {
    macro_rules! capture {
        ($f:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../corelens-discover/fixtures/cumulus5/",
                $f
            ))
        };
    }
    let ok = |raw: &str| json!({"status": "ok", "raw": raw, "rows": []});
    let system = "                   operational          applied\n-----------------  -------------------  -----------------\nhostname           leaf-b02             leaf-b02\nproduct-name       Cumulus Linux\n";
    let script = json!({
        "nv show system": ok(system),
        "nv show system -o json": ok(r#"{"hostname": "leaf-b02", "product-name": "Cumulus Linux"}"#),
        "nv show platform -o json": ok(r#"{"manufacturer": "Mellanox", "system-type": "MSN2010", "serial-number": "MT0000EXMP", "system-mac": "1c:34:da:00:28:3f"}"#),
        "nv show system version -o json": {"status": "unsupported", "raw": "Error: The requested item does not exist.", "rows": []},
        "nv show system version": ok(capture!("nv_show_system_version.txt")),
        "nv show vrf": ok(capture!("nv_show_vrf.txt")),
        "nv show vrf -o json": ok(r#"{"default": {"table": 254}, "mgmt": {"table": 1001}}"#),
        "nv show interface -o json": ok(r#"{"eth0": {"type": "eth"}}"#),
        "nv show interface": ok(capture!("nv_show_interface.txt")),
        // The switch's answer — names, descriptions, models, and no address the reader found.
        "nv show interface lldp-detail -o json": ok(r#"{"swp1": {"lldp": {"neighbor": {"cx-1": {"chassis": {"system-name": "cx-1", "system-description": "HPE ANW JL727A  ML.10.18.1002", "capability": {"is-bridge": "on"}}, "port": {"name": "1/1/50"}}}}}, "swp9": {"lldp": {"neighbor": {"access-a1.lab.example.net": {"chassis": {"system-name": "access-a1.lab.example.net"}, "lldp-med": {"inventory": {"model": "WS-C3560-24PS"}}}}}}}"#),
        "nv show interface lldp-detail": ok(capture!("lldpcli_show_neighbors_details.txt")),
        "nv show bridge domain br_default vlan -o json": ok(r#"{"1": {}, "110": {}, "250": {"vni": {"10250": {}}}}"#),
        "nv show bridge domain br_default port -o json": {"status": "unsupported", "raw": "Error: The requested item does not exist.", "rows": []},
        "nv show bridge domain br_default port vlan": ok(capture!("nv_show_bridge_domain_port_vlan.txt")),
        "nv show bridge domain br_default stp -o json": {"status": "unsupported", "raw": "", "rows": []},
        "nv show bridge domain br_default stp": ok(capture!("nv_show_bridge_domain_stp.txt")),
        "nv show vrf default router rib ipv4 route -o json": ok(r#"{"0.0.0.0/0": {"route-entry": {"1": {"protocol": "ospf", "distance": 110, "metric": 10, "flags": {"selected": {}}, "via-entry": {"10.66.250.1": {"type": "ip-address", "interface": "vlan250"}}}}}}"#),
        "nv show vrf default router rib ipv6 route -o json": {"status": "unsupported", "raw": "", "rows": []},
        "nv show vrf default router rib ipv6 route": ok(capture!("nv_show_rib_ipv6_route.txt")),
        "nv show vrf default router ospf neighbor -o json": ok(r#"{"10.254.254.254": {"interface": {"vlan250": {"local-ip": {"10.66.250.3": {"neighbor-ip": "10.66.250.1", "state": "full", "role": "DROther", "area-id": "0.0.0.0"}}}}}}"#),
        "nv show nve vxlan -o json": ok(r#"{"enable": "off"}"#),
        "nv show nve vxlan": ok(capture!("nv_show_nve_vxlan.txt")),
        "ip -j neigh": ok(r#"[{"dst": "10.66.110.50", "dev": "vlan110", "lladdr": "00:50:56:aa:bb:cc", "state": ["REACHABLE"]}]"#)
    });
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let target = Target {
        host: "198.51.100.12".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cumulus_nvue"));
    assert_eq!(run.identified_by.as_deref(), Some("nv show system"));
    let rows = |id: &str| {
        run.results
            .iter()
            .find(|r| r.step.id == id)
            .map(|r| (r.step.cmd.clone(), r.outcome.rows.clone()))
            .unwrap_or_else(|| {
                panic!(
                    "{id} did not run: {:?}",
                    run.results.iter().map(|r| &r.step.id).collect::<Vec<_>>()
                )
            })
    };
    // JSON read where it read.
    let (cmd, platform) = rows("nv_show_platform");
    assert_eq!(cmd, "nv show platform -o json");
    assert_eq!(
        (
            platform[0]["model"].as_str(),
            platform[0]["serial"].as_str()
        ),
        (Some("MSN2010"), Some("MT0000EXMP"))
    );
    let (cmd, vlans) = rows("nv_show_bridge_domain_vlan");
    assert_eq!(
        (cmd.as_str(), vlans.len()),
        ("nv show bridge domain br_default vlan -o json", 3)
    );
    assert_eq!(vlans[2]["vni"], "10250");
    let (_, rib) = rows("nv_show_rib_ipv4");
    assert_eq!(
        (rib[0]["prefix"].as_str(), rib[0]["next_hop"].as_str()),
        (Some("0.0.0.0/0"), Some("10.66.250.1"))
    );
    let (_, ospf) = rows("nv_show_ospf_neighbor");
    assert_eq!(
        (
            ospf[0]["neighbor_id"].as_str(),
            ospf[0]["address"].as_str(),
            ospf[0]["state"].as_str()
        ),
        (Some("10.254.254.254"), Some("10.66.250.1"), Some("full"))
    );
    // Refused, or JSON it could not read: the captured table, and the step says so.
    let (cmd, version) = rows("nv_show_system_version");
    assert_eq!(
        (cmd.as_str(), version[0]["os_version"].as_str()),
        ("nv show system version", Some("5.18.0"))
    );
    let (cmd, ifaces) = rows("nv_show_interface");
    assert_eq!(
        cmd, "nv show interface",
        "a JSON with no address anywhere is a shape not known"
    );
    assert!(ifaces
        .iter()
        .any(|r| r["interface"] == "eth0" && r["ip_address"] == "198.51.100.12"));
    let (cmd, lldp) = rows("nv_show_interface_lldp_detail");
    assert_eq!(cmd, "nv show interface lldp-detail");
    assert!(lldp
        .iter()
        .any(|r| r["neighbor_name"] == "cx-1" && r["management_ip"] == "198.51.100.4"));
    assert_eq!(
        rows("nv_show_bridge_domain_port").0,
        "nv show bridge domain br_default port vlan"
    );
    assert!(rows("nv_show_bridge_domain_stp")
        .1
        .iter()
        .any(|r| r["interface"] == "peerlink" && r["port_state"] == "FWD"));
    assert!(rows("nv_show_rib_ipv6")
        .1
        .iter()
        .any(|r| r["prefix"] == "fe80::/64"));
    assert!(rows("nv_show_nve_vxlan").1.is_empty(), "VXLAN is off");
    assert!(
        run.log
            .iter()
            .any(|l| l.contains("asked `nv show interface lldp-detail` instead")),
        "{:?}",
        run.log
    );
    // Never sudo, never NCLU.
    assert!(!run
        .results
        .iter()
        .any(|r| r.step.cmd.starts_with("sudo") || r.step.cmd.starts_with("net ")));
}

/// A 6200 on ML.10.18, whose `show
/// version` opens `AOS-CX`. Once no catalog claimed it and the
/// collector gave up on it; now it is `aoscx`, and the commands its
/// verified templates read are what it is asked.
#[tokio::test]
async fn an_aruba_cx_on_10_18_is_recognised_and_collected() {
    let version = "-----------------------------------------------------------------------------\nAOS-CX\n(c) Copyright 2017-2026 Hewlett Packard Enterprise Development LP\n-----------------------------------------------------------------------------\nVersion      : ML.10.18.1002\nBuild ID     : AOS-CX:ML.10.18.1002:0ea5714e629d:202608270437\n";
    let script = json!({
        "show version": {"status": "ok", "raw": version, "rows": []},
        "show system": {"status": "ok", "raw": "Hostname : cx-1\nProduct Name : JL727A 6200F 48G CL4 4SFP+370W Swch\n", "rows": [{"hostname": "cx-1", "product_name": "JL727A 6200F 48G CL4 4SFP+370W Swch", "chassis_serial": "XX00EXAMPLE"}]},
        // Read by Corelens's own reader from the reply, whatever rows came with it.
        "show lldp neighbor-info detail": {"status": "ok", "raw": "Port                           : 1/1/50\nNeighbor Entries               : 1\nNeighbor System-Name           : leaf-b02\nNeighbor Chassis-ID            : 1c:34:da:00:28:3f\nNeighbor Management-Address    : 198.51.100.12\nNeighbor Port-ID               : swp1\nTTL                            : 120\n", "rows": []},
        "show arp all-vrfs": {"status": "ok", "raw": "", "rows": [{"ip_address": "198.51.100.12", "mac": "1c:34:da:00:28:3f", "port": "1/1/50", "vrf": "default"}]}
    });
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let target = Target {
        host: "198.51.100.4".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("aoscx"), "{:?}", run.log);
    assert_eq!(run.identified_by.as_deref(), Some("show version"));
    let cmds: Vec<&str> = run.results.iter().map(|r| r.step.cmd.as_str()).collect();
    for c in [
        "show system",
        "show lldp neighbor-info detail",
        "show arp all-vrfs",
        "show mac-address-table",
        "show interface",
        "show ip route all-vrfs",
        "show vlan",
    ] {
        assert!(cmds.contains(&c), "{c} not asked: {cmds:?}");
    }
    let lldp = run
        .results
        .iter()
        .find(|r| r.step.cmd == "show lldp neighbor-info detail")
        .unwrap();
    assert_eq!(lldp.outcome.rows[0]["neighbor_name"], "leaf-b02");
    assert_eq!(lldp.outcome.rows[0]["neighbor_port_id"], "swp1");
}

/// Newer EOS (cEOS 4.32.0F is one) refuses `show lacp neighbor` as
/// deprecated by `show lacp peer`, as recorded at
/// https://github.com/converg-collections/converg.verify/blob/426275a35c4101cb4773195fb876b22a4ce13d03/plugins/plugin_utils/bindings/eos_lag.py
/// (only that fact and the partner keys are taken from it). The partners
/// are then asked as `show lacp peer`, whose JSON names each member's
/// partner in the same keys, and still become neighbour rows. The reply is
/// reconstructed from documentation, invented addresses.
#[tokio::test]
async fn an_eos_switch_that_refuses_lacp_neighbor_is_asked_for_its_lacp_peers() {
    let partners = json!({"portChannels": {"Port-Channel1": {"interfaces": {
        "Ethernet1": {"partnerSystemId": "32768,02-00-92-00-03-01", "partnerPortId": 3, "partnerOperKey": "0x0001"},
        "Ethernet2": {"partnerSystemId": "32768,02-00-92-00-03-01", "partnerPortId": 4, "partnerOperKey": "0x0001"}
    }}}});
    let script = json!({
        "show version": {"status": "ok", "raw": "Arista DCS-7050SX3-48YC8\nHardware version: 11.00\nSerial number: FAKE0000EOS1\nSoftware image version: 4.32.0F\n", "rows": []},
        "show lacp neighbor | json": {"status": "unsupported", "raw": "% Unavailable command (This command is deprecated by 'show lacp peer')", "rows": []},
        "show lacp peer | json": {"status": "ok", "raw": "", "rows": [{"json": partners}]}
    });
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let loc = scripted(&script, "[]");
    let mut session = loc.session();
    let target = Target {
        host: "198.51.100.7".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("arista_eos"), "{:?}", run.log);
    let lacp = run
        .results
        .iter()
        .find(|r| r.step.id == "show_lacp_neighbor")
        .unwrap_or_else(|| {
            panic!(
                "not asked: {:?}",
                run.results.iter().map(|r| &r.step.cmd).collect::<Vec<_>>()
            )
        });
    assert_eq!(lacp.step.cmd, "show lacp peer | json", "{:?}", run.log);
    let rows = corelens_collect::tables::rows_for_step(
        &lacp.step,
        &corelens_collect::tables::rows_of("json", &lacp.outcome),
    );
    let mut far: Vec<(String, String)> = rows
        .iter()
        .filter(|n| n.table == "neighbor")
        .map(|n| {
            (
                n.columns["local_if"].clone(),
                n.columns["rem_port_id"].clone(),
            )
        })
        .collect();
    far.sort();
    assert_eq!(
        far,
        vec![
            ("Ethernet1".to_string(), "3".to_string()),
            ("Ethernet2".to_string(), "4".to_string())
        ],
        "{rows:#?}"
    );
}

/// Hopping: a device reached through the one that found it, the hop's
/// command spelled for that device's platform; and a hop that does not land
/// falling back to a session straight from here, as the classic crawler's does.
#[tokio::test]
async fn a_device_is_reached_through_another_and_a_hop_that_fails_falls_back_to_direct() {
    use corelens_collect::run::{hop_command, Transport};
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let through = |jump: &str| Target {
        host: "198.51.100.40".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        role_override: None,
        known_host_key: None,
        transport: Transport::Ssh,
        via: vec![ViaHop {
            host: jump.into(),
            port: 22,
            known_host_key: None,
            hop_command: hop_command("cisco_ios", "reader", "198.51.100.40").unwrap(),
            jump_login: None,
        }],
    };
    let mut session = scripted(&catalyst_script(), "[]").session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &through("192.0.2.1"),
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert!(run.failure.is_none(), "{:?}", run.log);
    assert_eq!(
        run.reached_via,
        vec!["192.0.2.1".to_string()],
        "{:?}",
        run.log
    );
    assert!(
        run.log
            .iter()
            .any(|l| l.contains("reaching 198.51.100.40 through 192.0.2.1")),
        "{:?}",
        run.log
    );

    let mut session = scripted(&catalyst_script(), "[]").session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &through("192.0.2.66"),
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert!(run.failure.is_none(), "{:?}", run.log);
    assert!(
        run.reached_via.is_empty(),
        "the direct session is not a hop: {:?}",
        run.reached_via
    );
    assert!(
        run.log
            .iter()
            .any(|l| l.contains("the hop did not land")
                && l.contains("reaching 198.51.100.40 directly")),
        "{:?}",
        run.log
    );
}

/// A login refused on the way through another device is the answer: the
/// device is not then opened straight from here, where the same login (and
/// the secret its privilege asked for) was offered a second time, and
/// where a device this machine does not reach turned the refusal into a
/// timeout that a run tries again. One open, `auth`, and the next saved
/// login is the caller's to try.
#[tokio::test]
async fn a_login_refused_through_a_hop_is_not_offered_again_directly() {
    use corelens_collect::run::{hop_command, Transport};
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    for transport in [Transport::Ssh, Transport::SshThenTelnet] {
        let target = Target {
            host: "198.51.100.40".into(),
            port: 22,
            os_hint: Some("cisco_ios".into()),
            role_override: None,
            known_host_key: None,
            transport,
            via: vec![ViaHop {
                host: "192.0.2.67".into(),
                port: 22,
                known_host_key: None,
                hop_command: hop_command("cisco_ios", "reader", "198.51.100.40").unwrap(),
                jump_login: None,
            }],
        };
        let device = scripted(&catalyst_script(), "[]");
        let mut session = device.session();
        let run = collect_device(
            &mut session,
            &catalogs,
            &target,
            &auth(),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        assert_eq!(run.failure.as_deref(), Some("auth"), "{:?}", run.log);
        let opens = device
            .requests()
            .iter()
            .filter(|r| r.as_str() == "open")
            .count();
        assert_eq!(opens, 1, "{:?}", device.requests());
        assert!(
            run.log.iter().any(|l| l
                == "the login was refused on the way to 198.51.100.40 (through 192.0.2.67: the next device did not accept the login); it was not offered again directly"),
            "{:?}",
            run.log
        );
        assert!(
            !run.log
                .iter()
                .any(|l| l.contains("the hop did not land") || l.contains("telnet")),
            "{:?}",
            run.log
        );
    }
}

/// A device that shows another key than its own when it is hopped to is
/// not then logged in to straight from here, over SSH or telnet.
#[tokio::test]
async fn a_changed_key_at_the_end_of_a_hop_is_not_gone_round() {
    use corelens_collect::run::{hop_command, Transport};
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    for transport in [Transport::Ssh, Transport::SshThenTelnet] {
        let target = Target {
            host: "198.51.100.40".into(),
            port: 22,
            os_hint: Some("cisco_ios".into()),
            role_override: None,
            known_host_key: None,
            transport,
            via: vec![ViaHop {
                host: "192.0.2.68".into(),
                port: 22,
                known_host_key: None,
                hop_command: hop_command("cisco_ios", "reader", "198.51.100.40").unwrap(),
                jump_login: None,
            }],
        };
        let device = scripted(&catalyst_script(), "[]");
        let mut session = device.session();
        let run = collect_device(
            &mut session,
            &catalogs,
            &target,
            &auth(),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        assert_eq!(run.failure.as_deref(), Some("host_key"), "{:?}", run.log);
        let opens = device
            .requests()
            .iter()
            .filter(|r| r.as_str() == "open")
            .count();
        assert_eq!(opens, 1, "{:?}", device.requests());
    }
}

/// Something on the loopback that says `first` when a connection opens,
/// the way an SSH server sends its version line; with it, the count of
/// bytes sent to it.
async fn saying(first: &'static [u8]) -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&sent);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let counted = Arc::clone(&counted);
            tokio::spawn(async move {
                let _ = stream.write_all(first).await;
                let mut buf = [0u8; 256];
                while let Ok(n) = stream.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    counted.fetch_add(n, std::sync::atomic::Ordering::SeqCst);
                }
            });
        }
    });
    (port, sent)
}

/// An address reached through another device is logged in to straight
/// from here when the hop does not land, and over telnet no hop is tried
/// at all. Where the run does not log in to servers, that direct login is
/// not sent to what its SSH server's version line says is a server:
/// nothing is sent to it, and the run says why.
#[tokio::test]
async fn a_server_behind_a_hop_that_did_not_land_is_sent_no_direct_login() {
    use corelens_collect::run::{hop_command, Transport};
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let (port, sent) = saying(b"SSH-2.0-OpenSSH_8.9p1 Ubuntu-3ubuntu0.6\r\n").await;
    let target = |transport| Target {
        host: "127.0.0.1".into(),
        port,
        os_hint: Some("cisco_ios".into()),
        role_override: None,
        known_host_key: None,
        transport,
        via: vec![ViaHop {
            host: "192.0.2.66".into(),
            port: 22,
            known_host_key: None,
            hop_command: hop_command("cisco_ios", "reader", "127.0.0.1").unwrap(),
            jump_login: None,
        }],
    };
    let asks = RunOptions {
        asks_server_before_direct: true,
        ..RunOptions::default()
    };
    // The hop is tried, does not land, and the direct session is not opened.
    let device = scripted(&catalyst_script(), "[]");
    let mut session = device.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target(Transport::Ssh),
        &auth(),
        &asks,
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("server_host"), "{:?}", run.log);
    let opens = |d: &Scripted| d.requests().iter().filter(|r| r.as_str() == "open").count();
    assert_eq!(opens(&device), 1, "{:?}", device.requests());
    assert!(
        run.log.iter().any(|l| l.contains("the hop did not land"))
            && run.log.iter().any(|l| l.contains("is a server")
                && l.contains("Ubuntu")
                && l.contains("Servers is not ticked")),
        "{:?}",
        run.log
    );
    // Over telnet no hop is tried and nothing is opened at all.
    let device = scripted(&catalyst_script(), "[]");
    let mut session = device.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target(Transport::Telnet),
        &auth(),
        &asks,
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("server_host"), "{:?}", run.log);
    assert_eq!(opens(&device), 0, "{:?}", device.requests());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        sent.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "nothing was sent to the server"
    );

    // A run that logs in to servers goes on to the direct session as before.
    let device = scripted(&catalyst_script(), "[]");
    let mut session = device.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target(Transport::Ssh),
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_ne!(run.failure.as_deref(), Some("server_host"), "{:?}", run.log);
    assert_eq!(opens(&device), 2, "{:?}", device.requests());
}

#[test]
fn the_hop_command_is_spelled_for_the_device_it_runs_on() {
    use corelens_collect::run::hop_command;
    assert_eq!(
        hop_command("cisco_ios", "ops", "192.0.2.5").as_deref(),
        Some("ssh -l ops 192.0.2.5")
    );
    assert_eq!(
        hop_command("fortios", "ops", "192.0.2.5").as_deref(),
        Some("execute ssh ops@192.0.2.5")
    );
    assert_eq!(
        hop_command("arista_eos", "ops", "192.0.2.5").as_deref(),
        Some("ssh ops@192.0.2.5")
    );
    assert!(hop_command("cumulus", "ops", "192.0.2.5")
        .unwrap()
        .contains("UserKnownHostsFile=/dev/null"));
    // A wireless controller is reached past, never hopped from.
    assert_eq!(hop_command("cisco_wlc_aireos", "ops", "192.0.2.5"), None);
}

/// A device its last run identified is opened straight as that OS: one
/// session, its version asked and checked inside it. A device remembered
/// as another OS than its version reply names is closed and fingerprinted
/// afresh, and collected as what it is. An OS whose forms open sessions of
/// their own (the ASA catalog's FTD) is fingerprinted as before.
#[tokio::test]
async fn a_device_remembered_from_its_last_run_is_opened_once() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let target = Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let remembered_as = |os: &str| RunOptions {
        light_only: true,
        remembered_os: [("192.0.2.10".to_string(), os.to_string())].into(),
        ..Default::default()
    };
    let opens = |loc: &Scripted| loc.requests().iter().filter(|r| *r == "open").count();

    // Remembered as what it is: one session.
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &remembered_as("cisco_ios"),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(run.identified_by.as_deref(), Some("show version"));
    assert_eq!(opens(&loc), 1, "{:?}", loc.requests());
    assert!(run.version_text.contains("C2960X"), "{}", run.version_text);
    assert!(!run.results.is_empty(), "the plan ran");

    // Remembered as another OS: the version reply says otherwise, so the
    // session is closed, the device fingerprinted, and opened as what it is.
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &remembered_as("arista_eos"),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(opens(&loc), 3, "{:?}", loc.requests());
    assert!(
        run.log
            .iter()
            .any(|l| l.contains("did not answer as arista_eos does")),
        "{:?}",
        run.log
    );
    assert!(!run.results.is_empty(), "the plan ran");

    // Remembered as an OS whose forms open sessions of their own: the
    // memory is not used, so the device is fingerprinted as on a first run.
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &remembered_as("cisco_asa"),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(opens(&loc), 2, "{:?}", loc.requests());

    // Remembered as an OS no catalog reads any more (an earlier version
    // read ESXi hosts): fingerprinted as on a first run, nothing refused.
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &remembered_as("esxi"),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(opens(&loc), 2, "{:?}", loc.requests());

    // And with nothing remembered, two: the fingerprint's and the collection's.
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(opens(&loc), 2, "{:?}", loc.requests());
}

/// A device opened as its remembered OS whose session timed out is the
/// device's failure, as on any run: a timeout may be a port that never
/// answered or a login still waiting on its approval, so the login is not
/// sent a second time to fingerprint it.
#[tokio::test]
async fn a_remembered_device_whose_session_timed_out_is_not_logged_in_to_again() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    // 192.0.2.23 answers nothing on SSH in the scripted session.
    let target = Target {
        host: "192.0.2.23".into(),
        port: 22,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let loc = scripted(&catalyst_script(), "[]");
    let mut session = loc.session();
    let run = collect_device(
        &mut session,
        &catalogs,
        &target,
        &auth(),
        &RunOptions {
            light_only: true,
            remembered_os: [("192.0.2.23".to_string(), "cisco_ios".to_string())].into(),
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("no_answer"), "{:?}", run.log);
    let opens = loc.requests().iter().filter(|r| *r == "open").count();
    assert_eq!(opens, 1, "{:?}", loc.requests());
    assert!(
        run.log
            .iter()
            .any(|l| l.contains("the next run recognises it afresh")),
        "{:?}",
        run.log
    );
}
