//! Changes on the simulated campus (`crates/corelens-sim/networks/campus`),
//! end to end: the project drawn at the simulator's addresses, a collection
//! run of the campus as it is written to the database with no sidecar, a
//! proposal approved the way the window approves it, and the push, its
//! checks before and after, and the comparison over the devices' own
//! replies, which change as the simulator's effects say a configured line
//! changes them. Every address dialled is on loopback.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::*;
use crate::diagnose::score::{network, project_of};
use crate::mcp::{execute, Activity, Host, Source};
use corelens_sim::{Network, Simulator};

const RAN_AT: u64 = 1_767_225_600_000;

fn repo() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

struct Campus {
    sim: Simulator,
    state: AppState,
    hub: ChangeHub,
    shown: Arc<Mutex<Vec<Change>>>,
}

/// The campus as a collection run reads it, from its replies.
fn offline_runs(net: &Network) -> Vec<corelens_collect::run::DeviceRun> {
    let catalog = corelens_catalog::load_dir(&repo().join("resources/catalog")).unwrap().into_iter().find(|c| c.os == "cisco_ios").unwrap();
    let options = corelens_collect::run::RunOptions { engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(repo().join("resources/templates/ntc")))), ..Default::default() };
    net.devices
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
            corelens_collect::reply::device_run_from_replies(&catalog, &d.spec.address, &format!("{}#", d.spec.name), reply, &options, RAN_AT + i as u64 * 1000)
        })
        .collect()
}

/// The campus served, drawn as the project, with a collection run of it
/// when `with_run`.
async fn campus(with_run: bool) -> Campus {
    let net = network("campus");
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    let package: db::ProjectPackage = serde_json::from_value(json!({
        "meta": { "id": "p1", "name": "Simulated", "customer": "", "site": "HQ", "created_at": 1, "updated_at": 1 },
        "document_version": 1,
        "document": project_of(&net)
    }))
    .unwrap();
    {
        let conn = state.db.lock().unwrap();
        db::upsert_project(&conn, &package).unwrap();
        if with_run {
            crate::collection::write_offline_run(&conn, "p1", &offline_runs(&net)).unwrap();
        }
    }
    Campus { sim, state, hub: ChangeHub::default(), shown: Arc::new(Mutex::new(Vec::new())) }
}

impl Campus {
    fn host<'a>(&'a self, emit: &'a (dyn Fn(&Activity) + Send + Sync), emit_change: &'a (dyn Fn(&Change) + Send + Sync)) -> Host<'a> {
        Host { state: &self.state, templates: Some(repo().join("resources/templates/ntc")), ssh_port: self.sim.port(), emit, changes: Some(&self.hub), emit_change, source: Source::Mcp { client: Some("test-client 1".into()) }, app: None }
    }

    /// Proposes `arguments`, approves every device with its name typed, and
    /// returns the change as recorded.
    async fn approve(&self, arguments: Value) -> Change {
        let emit = |_: &Activity| {};
        let shown = Arc::clone(&self.shown);
        let emit_change = move |c: &Change| shown.lock().unwrap().push(c.clone());
        let host = self.host(&emit, &emit_change);
        let call = execute(&host, "propose_config_change", arguments);
        tokio::pin!(call);
        let c = crate::test_wait::while_running(&mut call, "a proposal to be shown", || self.shown.lock().unwrap().iter().rev().find(|c| c.status == ChangeStatus::Pending && self.hub.is_waiting(&c.id)).cloned()).await;
        let typed: Vec<String> = c.targets.iter().map(|t| t.device.clone()).collect();
        decide_as_operator(&self.state, &self.hub, &c.id, c.targets.iter().map(|t| t.seq).collect(), &typed, None).unwrap();
        let outcome = call.await;
        assert!(!outcome.is_error, "{}", outcome.text);
        store::get(&self.state.db.lock().unwrap(), &c.id).unwrap().unwrap()
    }

    async fn roll_back(&self, id: &str, seq: u32) -> Change {
        let emit = |_: &Activity| {};
        let emit_change = |_: &Change| {};
        let mut host = self.host(&emit, &emit_change);
        host.source = Source::Operator;
        rollback::roll_back_approved(&host, id, seq).await.unwrap()
    }

    /// Every address a login went to.
    fn dialled(&self) -> Vec<String> {
        let conn = self.state.db.lock().unwrap();
        let mut st = conn.prepare("SELECT DISTINCT target FROM credential_use").unwrap();
        st.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect()
    }

    fn on_loopback(&self) {
        let dialled = self.dialled();
        assert!(!dialled.is_empty());
        assert!(dialled.iter().all(|a| a.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.octets()[0] == 127)), "{dialled:?}");
        assert!(self.sim.listening().iter().all(|(_, a)| a.ip().is_loopback()));
    }
}

fn change(target: &str, commands: &[&str], reason: &str) -> Value {
    json!({ "target": target, "commands": commands, "reason": reason })
}

fn checks_of(t: &Target) -> &checks::Checks {
    t.checks.as_ref().unwrap_or_else(|| panic!("no checks: {}", t.message))
}

/// Every row compared fact by fact, nothing regressed, and each reading
/// names its device, command and time.
fn clean(t: &Target) {
    let c = checks_of(t);
    let regressed: Vec<&checks::Moved> = c.rows.iter().flat_map(|r| r.moved.iter()).filter(|m| !m.expected).collect();
    assert!(regressed.is_empty(), "{}: regressed {regressed:#?}", t.device);
    let not: Vec<(&str, checks::Compared, Option<String>, Option<String>)> =
        c.rows.iter().filter(|r| r.compared != checks::Compared::Facts).map(|r| (r.command.as_str(), r.compared, r.before.as_ref().and_then(|b| b.why.clone()), r.after.as_ref().and_then(|a| a.why.clone()))).collect();
    assert!(not.is_empty(), "{}: not compared {not:#?}", t.device);
    assert_eq!(c.verdict, checks::Verdict::Clean);
    for r in &c.rows {
        let (b, a) = (r.before.as_ref().unwrap(), r.after.as_ref().unwrap());
        assert!(r.device == t.device && !r.command.is_empty() && b.ran_ms > 0 && a.ran_ms >= b.ran_ms && b.clock == "computed", "{r:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_port_shut_on_acc_1_moves_only_its_own_facts_and_is_confirmed() {
    let lab = campus(true).await;
    let c = lab.approve(change("ACC-1", &["interface GigabitEthernet1/0/3", "shutdown"], "close a user port")).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    // The plan's gates came from the run: ACC-1 switches, so its port
    // status is read.
    let plan = t.check_plan.as_ref().unwrap();
    assert!(matches!(plan.gates, checks::Gates::Run { .. }), "{plan:?}");
    assert!(plan.steps.iter().any(|s| s.command == "show interfaces status"), "{plan:?}");
    clean(t);
    let moved: Vec<&checks::Moved> = checks_of(t).rows.iter().flat_map(|r| r.moved.iter()).collect();
    assert!(moved.iter().any(|m| m.table == "interface" && m.key.contains("1/0/3")), "{moved:#?}");
    assert!(moved.iter().all(|m| m.device == "ACC-1"), "{moved:#?}");
    assert_eq!(lab.sim.effects_in_force(), ["acc-1-user-port-shut"]);
    // Nothing was confirmed on a device with no timer, and nothing saved.
    let asked: Vec<String> = lab.sim.asked().into_iter().filter(|a| a.device == "ACC-1").map(|a| a.command).collect();
    assert!(!asked.iter().any(|a| a.starts_with("write") || a.contains("startup-config")), "{asked:?}");
    // The baseline was read before the checkpoint, the post-checks after the push.
    let at = |cmd: &str| asked.iter().position(|a| a == cmd).unwrap_or_else(|| panic!("{cmd}: {asked:?}"));
    let last = |cmd: &str| asked.iter().rposition(|a| a == cmd).unwrap();
    let copy = asked.iter().position(|a| a.starts_with("copy running-config flash:corelens-")).unwrap();
    let conf = asked.iter().position(|a| a == "configure terminal").unwrap_or_else(|| panic!("{asked:?}"));
    assert!(at("show interfaces status") < copy && copy < conf && conf < last("show interfaces status"), "{asked:?}");
    lab.on_loopback();
}

#[tokio::test(flavor = "multi_thread")]
async fn dist_1_s_uplink_shut_moves_routes_as_ospf_reconverges_and_is_confirmed() {
    let lab = campus(true).await;
    let c = lab.approve(change("DIST-1", &["interface TwentyFiveGigE1/1/1", "shutdown"], "take the uplink to CORE-1 out")).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    clean(t);
    let plan = t.check_plan.as_ref().unwrap();
    for cmd in ["show ip ospf neighbor", "show ip route", "show cdp neighbors detail"] {
        assert!(plan.steps.iter().any(|s| s.command == cmd), "{cmd}: {plan:#?}");
    }
    assert!(plan.left_out.iter().any(|l| l.command == "show ip route summary"), "{:?}", plan.left_out);
    let moved: Vec<&checks::Moved> = checks_of(t).rows.iter().flat_map(|r| r.moved.iter()).collect();
    // The /31 on the link is gone, the adjacency and the neighbour across it
    // are lost, and routes through CORE-1 moved to CORE-2: every one expected.
    for (table, key) in [("route", "10.0.1.2 31"), ("routing_neighbor", "10.0.1.2"), ("neighbor", "CORE-1")] {
        assert!(moved.iter().any(|m| m.table == table && m.key.contains(key) && m.expected), "{table} {key}: {moved:#?}");
    }
    assert!(moved.iter().any(|m| m.table == "route" && m.change == "changed" && m.expected), "a route reconverged: {moved:#?}");
    assert_eq!(lab.sim.effects_in_force(), ["dist-1-uplink-shut"]);
    lab.on_loopback();
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_run_only_the_commands_every_device_answers_are_read_and_the_plan_says_so() {
    let lab = campus(false).await;
    let c = lab.approve(change("ACC-1", &["interface GigabitEthernet1/0/3", "shutdown"], "close a user port")).await;
    let t = &c.targets[0];
    let plan = t.check_plan.as_ref().unwrap();
    assert_eq!(plan.gates, checks::Gates::NoRun);
    assert!(plan.note.contains("no collection run"), "{}", plan.note);
    assert!(!plan.steps.iter().any(|s| s.command == "show interfaces status"), "gated on a capability no run found: {plan:#?}");
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    clean(t);
    lab.on_loopback();
}

/// Plan rollback, its rollback proposal approved, which on a device with no
/// timer restores the copy kept on flash before the push, brings back the replies of the campus as it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_rolled_back_from_its_flash_copy_restores_the_base_replies() {
    let lab = campus(true).await;
    let c = lab.approve(change("ACC-1", &["interface GigabitEthernet1/0/3", "shutdown"], "close a user port")).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified, "{}", c.targets[0].message);
    assert_eq!(lab.sim.effects_in_force(), ["acc-1-user-port-shut"]);
    let back = lab.roll_back(&c.id, 0).await;
    assert_eq!(back.targets[0].status, TargetStatus::RolledBack, "{}", back.targets[0].message);
    assert!(lab.sim.effects_in_force().is_empty(), "{:?}", lab.sim.effects_in_force());
    lab.on_loopback();
}
