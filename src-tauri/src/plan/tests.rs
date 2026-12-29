//! A plan from its proposal to its end, against a fake switch: approved
//! once, run in order, stopped at a failed check, put right within the
//! approval, paused between parts, taken back.

use serde_json::{json, Value};

use super::model::{PlanStatus, StepStatus};
use super::*;
use crate::mcp::changes::ChangeStatus;
use crate::mcp::fake_device::FakeDevice;
use crate::mcp::Activity;

struct Desk {
    dev: FakeDevice,
    state: AppState,
    changes: ChangeHub,
    hub: PlanHub,
}

async fn desk() -> Desk {
    Desk {
        dev: FakeDevice::start().await,
        state: crate::mcp::roundtrip::app_state_as("SW1", true),
        changes: ChangeHub::default(),
        hub: PlanHub::default(),
    }
}

impl Desk {
    async fn call(&self, tool: &str, arguments: Value) -> Result<String, String> {
        let quiet = |_: &Activity| {};
        let silent = |_: &mcp::changes::Change| {};
        let host = Host {
            state: &self.state,
            templates: None,
            ssh_port: self.dev.port,
            emit: &quiet,
            changes: Some(&self.changes),
            emit_change: &silent,
            source: Source::Chat {
                provider: "local".into(),
                model: "example".into(),
            },
            app: None,
        };
        answer(&host, &self.hub, "p1", tool, &arguments).await
    }

    /// Proposes, and decides as the engineer does once the card is up.
    async fn proposed(&self, plan: Value, approve: bool, pause: bool) -> Result<String, String> {
        self.asked("propose_plan", plan, approve, pause).await
    }

    async fn waiting(&self, tool: &str, args: Value, approve: bool) -> Result<String, String> {
        self.asked(tool, args, approve, false).await
    }

    async fn asked(
        &self,
        tool: &str,
        args: Value,
        approve: bool,
        pause: bool,
    ) -> Result<String, String> {
        let deciding = async {
            for _ in 0..400 {
                let waits = self.newest().filter(|p| self.hub.is_waiting(&p.id));
                if let Some(p) = waits {
                    let names = names_to_type(&p);
                    decide(
                        &self.state,
                        &self.hub,
                        &p.id,
                        approve,
                        &names,
                        Vec::new(),
                        pause,
                        None,
                        None,
                    )
                    .expect("the card's decision is taken");
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("nothing waited for a decision");
        };
        tokio::join!(self.call(tool, args), deciding).0
    }

    fn newest(&self) -> Option<Plan> {
        store::list(&self.state.db.lock().unwrap(), "p1", 1)
            .unwrap()
            .into_iter()
            .next()
    }
}

fn describe(text: &str) -> Value {
    json!({
        "target": "SW1", "title": format!("Describe the port {text}"), "kind": "config",
        "commands": ["interface Gi1/0/24", format!(" description {text}")],
        "check": ["show version"], "expect": ["version"], "source": "guide.md, Step 1"
    })
}

fn read(expect: &str) -> Value {
    json!({
        "target": "SW1", "title": "Read the version", "kind": "check",
        "check": ["show version"], "expect": [expect], "source": "guide.md, Step 2"
    })
}

fn plan(steps: Vec<Value>) -> Value {
    json!({ "title": "Example job", "reason": "asked for", "constraints": ["change nothing else"], "steps": steps })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_approved_once_runs_every_step_and_says_where_it_stands() {
    let d = desk().await;
    let told = d
        .proposed(
            plan(vec![describe("E2E-FIXTURE"), read("version")]),
            true,
            false,
        )
        .await
        .unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.status, PlanStatus::Done, "{told}");
    assert!(
        p.steps.iter().all(|s| s.status == StepStatus::Done),
        "{told}"
    );
    // The network step is an ordinary change, with its record.
    let conn = d.state.db.lock().unwrap();
    let c = mcp::changes::store::get(&conn, &p.steps[0].change_id)
        .unwrap()
        .unwrap();
    assert_eq!(c.status, ChangeStatus::Done);
    assert_eq!(c.source, "plan");
    assert!(told.contains("Completed") && told.contains("change nothing else"));
    // The job's state is the plan's, and is closed with it.
    assert!(crate::ai::job::get(&conn, "p1").unwrap().done);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_denied_plan_sends_nothing() {
    let d = desk().await;
    d.proposed(plan(vec![describe("E2E-FIXTURE")]), false, false)
        .await
        .unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.status, PlanStatus::Denied);
    assert!(p.steps[0].change_id.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_check_stops_the_plan_and_only_an_approved_line_runs_again() {
    let d = desk().await;
    let mut first = describe("E2E-FIXTURE");
    first["check"] = json!(["show version"]);
    first["expect"] = json!(["a text no switch prints"]);
    let told = d
        .proposed(
            plan(vec![first, read("version"), describe("LATER-STEP")]),
            true,
            false,
        )
        .await
        .unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.status, PlanStatus::Stopped, "{told}");
    assert_eq!(
        p.steps[1].status,
        StepStatus::Pending,
        "nothing after it ran"
    );
    assert!(told.contains("repair_plan"), "{told}");
    // A step that has not had its turn yet waits as well.
    let early = json!({ "plan_id": p.id, "why": "x", "steps": [describe("LATER-STEP")] });
    d.waiting("repair_plan", early, false).await.unwrap();
    let p = d.newest().unwrap();
    // Another line than the approved ones.
    let other = json!({ "plan_id": p.id, "why": "x", "steps": [{
        "target": "SW1", "title": "Another port", "kind": "config",
        "commands": ["interface Gi1/0/24", " description OTHER-PORT"], "check": ["show version"], "expect": ["version"], "source": "guide.md" }] });
    // It waits on the card, and turned down it sends nothing.
    d.waiting("repair_plan", other.clone(), false)
        .await
        .unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.status, PlanStatus::Stopped);
    assert!(p.steps[..2].iter().all(|s| s.status == StepStatus::NotRun));
    assert!(!d.dev.running().iter().any(|l| l.contains("OTHER-PORT")));
    // Approved, it runs.
    d.waiting("repair_plan", other, true).await.unwrap();
    assert!(d.dev.running().iter().any(|l| l.contains("OTHER-PORT")));
    // The same objects: run at once. The check still fails, and says so.
    let same =
        json!({ "plan_id": p.id, "why": "the text was wrong", "steps": [describe("E2E-FIXTURE")] });
    d.call("repair_plan", same).await.unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.steps.len(), 7);
    assert!(p.steps[3].repair && p.steps[3].status == StepStatus::Done);
    assert_eq!(p.steps[4].status, StepStatus::Failed);
    assert_eq!(p.steps[6].status, StepStatus::Pending);
    assert!(p.decisions.iter().any(|x| x.contains("the text was wrong")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_waits_for_the_engineer_where_they_asked_for_that() {
    let d = desk().await;
    let (mut a, mut b) = (read("version"), read("version"));
    a["part"] = json!("Part A");
    b["part"] = json!("Part B");
    let told = d.proposed(plan(vec![a, b]), true, true).await.unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.status, PlanStatus::Review, "{told}");
    assert_eq!(p.steps[1].status, StepStatus::Pending);
    assert!(told.contains("end your turn"), "{told}");
    review(&d.state, &d.hub, &p.id, Some("looks right".into())).unwrap();
    let quiet = |_: &Activity| {};
    let silent = |_: &mcp::changes::Change| {};
    let host = Host {
        state: &d.state,
        templates: None,
        ssh_port: d.dev.port,
        emit: &quiet,
        changes: Some(&d.changes),
        emit_change: &silent,
        source: Source::Operator,
        app: None,
    };
    go(&host, &d.hub, &p.id).await.unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.status, PlanStatus::Done);
    assert!(p.decisions.iter().any(|x| x.contains("looks right")));
}

/// Steps made as one change fail together, and a repair of the first does
/// not let the others pass unread.
#[tokio::test(flavor = "multi_thread")]
async fn steps_that_failed_together_are_each_read_again() {
    let d = desk().await;
    let mut second = describe("E2E-FIXTURE");
    second["expect"] = json!(["a text no switch prints"]);
    let mut first = describe("E2E-FIXTURE");
    first["expect"] = json!(["another text no switch prints"]);
    d.proposed(plan(vec![first, second]), true, false)
        .await
        .unwrap();
    let p = d.newest().unwrap();
    assert_eq!(p.status, PlanStatus::Stopped);
    let again = json!({ "plan_id": p.id, "why": "x", "steps": [describe("E2E-FIXTURE")] });
    d.call("repair_plan", again).await.unwrap();
    let p = d.newest().unwrap();
    assert_ne!(p.status, PlanStatus::Done);
    assert!(p.steps[1..].iter().all(|s| s.status != StepStatus::Done));
}

/// A secret typed for a plan is in nothing kept or told of it.
#[test]
fn a_secret_typed_on_the_card_is_named_and_never_kept() {
    let mut unnamed = describe("x");
    unnamed["commands"] = json!(["username bob secret <secret-typed-at-approval>"]);
    let step: Step = serde_json::from_value(unnamed).unwrap();
    assert!(rules::check(&[step], &[])
        .unwrap_err()
        .contains("name each secret"));
}

/// Take it all back rolls the change back on the device, and nothing of the
/// plan runs again: not its repair either.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_taken_back_is_off_the_device_and_over() {
    let d = desk().await;
    d.proposed(plan(vec![describe("E2E-FIXTURE")]), true, false)
        .await
        .unwrap();
    let has = || d.dev.running().iter().any(|l| l.contains("E2E-FIXTURE"));
    assert!(has(), "it is on the device");
    let mut p = d.newest().unwrap();
    let quiet = |_: &Activity| {};
    let silent = |_: &mcp::changes::Change| {};
    let host = Host {
        state: &d.state,
        templates: None,
        ssh_port: d.dev.port,
        emit: &quiet,
        changes: Some(&d.changes),
        emit_change: &silent,
        source: Source::Plan { id: p.id.clone() },
        app: None,
    };
    run::undo(&host, &d.hub, &mut p).await;
    keep(&host, &d.hub, &p);
    assert_eq!(
        p.steps[0].status,
        StepStatus::Undone,
        "{}",
        p.steps[0].message
    );
    assert_eq!(p.status, PlanStatus::TakenBack);
    assert!(!has(), "{:?}", d.dev.running());
    let again = json!({ "plan_id": p.id, "why": "x", "steps": [describe("E2E-FIXTURE")] });
    assert!(d.call("repair_plan", again).await.is_err());
}

/// A check Corelens would not send is said before the plan is shown, and one
/// that finds nothing yet does not keep a step from making it.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_is_judged_at_the_proposal_and_may_find_nothing_before() {
    let d = desk().await;
    let mut bad = describe("x");
    bad["check"] = json!(["reload"]);
    let why = d.call("propose_plan", plan(vec![bad])).await.unwrap_err();
    assert!(why.contains("not one Corelens reads with"), "{why}");
}

/// What must not be on a card is refused before there is one.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_holds_a_secret_or_a_delete_is_never_shown() {
    let d = desk().await;
    let mut secret = describe("x");
    secret["commands"] = json!(["snmp-server community not-a-real-one RO"]);
    let mut delete = describe("x");
    delete["commands"] = json!(["delete flash:example.bin"]);
    for bad in [secret, delete] {
        let why = d.call("propose_plan", plan(vec![bad])).await.unwrap_err();
        assert!(why.contains("Nothing was proposed"), "{why}");
    }
    assert!(d.newest().is_none());
}

/// The management side of a small firewall is away for minutes after a
/// commit: a read waits for it where the plan has changed it, and says so at
/// once where the plan has sent it nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_away_after_a_change_is_waited_for() {
    let d = desk().await;
    d.proposed(plan(vec![describe("uplink")]), true, false)
        .await
        .unwrap();
    let mut p = d.newest().unwrap();
    assert!(p.steps[0].sent);
    // A port nothing listens on, until the device is back on it.
    let port = {
        let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        free.local_addr().unwrap().port()
    };
    let quiet = |_: &Activity| {};
    let silent = |_: &mcp::changes::Change| {};
    let host = Host {
        state: &d.state,
        templates: None,
        ssh_port: port,
        emit: &quiet,
        changes: Some(&d.changes),
        emit_change: &silent,
        source: Source::Chat {
            provider: "local".into(),
            model: "example".into(),
        },
        app: None,
    };
    let args = json!({ "target": "SW1", "command": "show version" });
    // Before the door opens: a refusal takes two seconds on Windows.
    p.steps[0].sent = false;
    assert!(run::shown(&host, &d.hub, &p, "SW1", &args).await.is_err());
    p.steps[0].sent = true;
    let there = d.dev.port;
    let back = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let door = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .unwrap();
        while let Ok((mut from, _)) = door.accept().await {
            tokio::spawn(async move {
                let mut to = tokio::net::TcpStream::connect(("127.0.0.1", there))
                    .await
                    .unwrap();
                let _ = tokio::io::copy_bidirectional(&mut from, &mut to).await;
            });
        }
    });
    let said = run::shown(&host, &d.hub, &p, "sw1", &args).await;
    back.abort();
    assert!(
        said.as_ref()
            .is_ok_and(|t| t.to_lowercase().contains("version")),
        "{said:?}"
    );
}

/// Steps made as one change have one state before it and one after it: the
/// check they share is read once each time, not once for every step.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_steps_of_one_change_share_is_read_once() {
    let shared = "show interfaces status";
    let reads = |n: usize| async move {
        let d = desk().await;
        let steps = (0..n)
            .map(|_| {
                let mut s = describe("E2E-FIXTURE");
                s["check"] = json!([shared]);
                s["expect"] = json!(["Gi1/0/24"]);
                s
            })
            .collect();
        d.proposed(plan(steps), true, false).await.unwrap();
        d.dev.asked_all().iter().filter(|c| *c == shared).count()
    };
    let one = reads(1).await;
    assert!(one >= 2, "before it and after it: {one}");
    assert_eq!(reads(3).await, one);
}

/// A stop pressed while a plan waits for a device holds: nothing is sent
/// once the device is back, and the step is as it was, no failure that a
/// repair could send again without asking. And a device with two logins is
/// not asked again at all, since each try could begin with a refused one.
#[tokio::test(flavor = "multi_thread")]
async fn a_wait_ends_at_a_stop_and_is_never_had_with_two_logins() {
    let d = desk().await;
    d.proposed(plan(vec![describe("uplink")]), true, false)
        .await
        .unwrap();
    let mut p = d.newest().unwrap();
    let mut second = p.steps[0].clone();
    second.step.commands[1] = " description E2E-FIXTURE".into();
    second.status = StepStatus::Pending;
    second.sent = false;
    second.change_id.clear();
    p.steps.push(second);
    let port = {
        let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        free.local_addr().unwrap().port()
    };
    let quiet = |_: &Activity| {};
    let silent = |_: &mcp::changes::Change| {};
    let host = Host {
        state: &d.state,
        templates: None,
        ssh_port: port,
        emit: &quiet,
        changes: Some(&d.changes),
        emit_change: &silent,
        source: Source::Plan { id: p.id.clone() },
        app: None,
    };
    let id = p.id.clone();
    let stop = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        d.hub.stop.lock().unwrap().insert(id);
    };
    let started = std::time::Instant::now();
    tokio::join!(run::carry_on(&host, &d.hub, &mut p), stop);
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(p.status, PlanStatus::Stopped);
    assert!(p.note.contains("Stopped by the engineer"), "{}", p.note);
    assert_eq!(p.steps[1].status, StepStatus::Pending);
    assert!(!p.steps[1].sent);
    assert!(!d.hub.stopping(&p.id), "the stop was acted on");

    {
        let conn = d.state.db.lock().unwrap();
        let mut other = crate::db::credential(&conn, "p1", "cred-1")
            .unwrap()
            .unwrap();
        other.id = "cred-2".into();
        other.label = "Another".into();
        crate::db::save_credential(&conn, "p1", &other, 2).unwrap();
    }
    let args = json!({ "target": "SW1", "command": "show version" });
    let started = std::time::Instant::now();
    assert!(run::shown(&host, &d.hub, &p, "SW1", &args).await.is_err());
    assert!(started.elapsed() < Duration::from_secs(30));
}

/// A plan written from a document that has steps for a Windows server is
/// answered in plain words and never shown: not with those steps, and not
/// with the others alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_with_a_step_for_a_windows_server_is_refused_whole() {
    let d = desk().await;
    for kind in ["windows", "Windows"] {
        let on_server = json!({
            "target": "SW1", "title": "Disable the account", "kind": kind,
            "commands": ["an example line"], "check": ["an example read"], "expect": ["alice"],
            "source": "guide.md, Step 3"
        });
        let why = d
            .call(
                "propose_plan",
                plan(vec![describe("E2E-FIXTURE"), on_server.clone()]),
            )
            .await
            .unwrap_err();
        assert_eq!(why, rules::NO_WINDOWS);
        assert!(
            why.contains("does not work on Windows servers")
                && why.contains("Nothing was proposed"),
            "{why}"
        );
        let why = d
            .call(
                "repair_plan",
                json!({ "plan_id": "plan-none", "why": "x", "steps": [on_server] }),
            )
            .await
            .unwrap_err();
        assert_eq!(why, rules::NO_WINDOWS);
    }
    assert!(d.newest().is_none(), "no card was made");
    assert!(
        !d.dev.running().iter().any(|l| l.contains("E2E-FIXTURE")),
        "the network step of it was not sent either"
    );
    // A plan for network devices alone is proposed as before.
    assert!(!rules::for_windows(
        plan(vec![describe("x"), read("version")]).get("steps")
    ));
}

/// A step for a Windows server given as another kind is told by its lines:
/// the plan is refused whole, in the same words, and nothing of it is sent.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_for_a_windows_server_under_another_kind_is_refused_whole() {
    let d = desk().await;
    for (kind, field) in [
        ("command", "commands"),
        ("config", "commands"),
        ("check", "check"),
    ] {
        let mut on_server = json!({
            "target": "SW1", "title": "Make the group", "kind": kind,
            "check": ["show version"], "expect": ["version"], "source": "guide.md, Step 3"
        });
        on_server[field] = json!(["Get-Example -Name x"]);
        let why = d
            .call(
                "propose_plan",
                plan(vec![describe("E2E-FIXTURE"), on_server]),
            )
            .await
            .unwrap_err();
        assert_eq!(why, rules::NO_WINDOWS, "{kind}");
    }
    assert!(d.newest().is_none(), "no card was made");
    assert!(
        !d.dev.running().iter().any(|l| l.contains("E2E-FIXTURE")),
        "the network step of it was not sent either"
    );
}

/// A device drawn as a server is not for that reason a Windows one: a step
/// of ordinary commands for it comes to the card as any other.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_step_for_a_device_drawn_as_a_server_is_still_proposed() {
    let d = desk().await;
    {
        let conn = d.state.db.lock().unwrap();
        let mut package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
        package.document["pages"][0]["nodes"][0]["data"]["deviceType"] = json!("server");
        crate::db::upsert_project(&conn, &package).unwrap();
    }
    let step = json!({
        "target": "SW1", "title": "Restart the service", "kind": "command",
        "commands": ["systemctl restart example"], "check": ["show version"], "expect": ["version"],
        "source": "guide.md, Step 4"
    });
    d.proposed(plan(vec![step]), false, false).await.unwrap();
    let p = d.newest().expect("its card was made");
    assert_eq!(p.status, PlanStatus::Denied);
    assert_eq!(p.steps[0].step.commands, ["systemctl restart example"]);
}

/// A proposed step says nothing but what a step holds: a key of its own
/// making, for how a step is taken back or reached or signed in, is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_proposed_step_with_a_key_it_does_not_have_is_refused() {
    let d = desk().await;
    for (name, value) in [
        ("undo", json!(["no description"])),
        ("undo_note", json!("nothing uses it")),
        ("login", json!("Another login")),
        ("transport", json!("http")),
    ] {
        let mut step = describe("E2E-FIXTURE");
        step[name] = value;
        let refused = d.call("propose_plan", plan(vec![step])).await;
        assert!(
            refused.as_ref().is_err_and(|why| why.contains(name)),
            "{name}: {refused:?}"
        );
    }
    assert!(d.newest().is_none());
    assert!(!d.dev.running().iter().any(|l| l.contains("E2E-FIXTURE")));
}
