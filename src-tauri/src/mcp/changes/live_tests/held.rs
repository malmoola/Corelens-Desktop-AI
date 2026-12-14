//! A device whose change waits on its confirm timer, or on the engineer's
//! Read it now or Plan rollback, takes no other change or save until that is
//! settled: on Junos any commit confirms the waiting `commit confirmed`,
//! and on IOS a save writes the waiting change to the configuration the
//! device starts with, where the revert timer cannot take it back.

use super::*;

const HELD: &str = "waiting for its timer or for your decision";

fn junos_second_change() -> Value {
    json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/1 description SECOND"], "reason": "a second label" })
}

fn ios_failing_verification() -> Value {
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    args
}

fn save_sw1() -> Value {
    json!({ "target": "SW1", "reason": "keep it" })
}

impl Lab {
    /// A tool call through `hub`: a hub of its own is the application
    /// opened again over the same database.
    async fn call_with(
        &self,
        hub: &ChangeHub,
        tool: &str,
        arguments: Value,
    ) -> corelens_mcp::Outcome {
        let emit = |_: &Activity| {};
        let shown = Arc::clone(&self.shown);
        let emit_change = move |c: &Change| shown.lock().unwrap().push(c.clone());
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(hub),
            emit_change: &emit_change,
            source: Source::Mcp {
                client: Some("test-client 1".into()),
            },
            app: None,
        };
        execute(&host, tool, arguments).await
    }

    /// Calls `tool`, approving every device of whatever proposal `hub`
    /// shows, until the call ends: a call refused before anything is shown
    /// ends without one.
    async fn approving_through(
        &self,
        hub: &ChangeHub,
        tool: &str,
        arguments: Value,
    ) -> corelens_mcp::Outcome {
        let call = self.call_with(hub, tool, arguments);
        tokio::pin!(call);
        let mut decided: Vec<String> = Vec::new();
        loop {
            tokio::select! {
                out = &mut call => return out,
                _ = tokio::time::sleep(Duration::from_millis(20)) => {
                    let waiting: Vec<Change> = self.shown.lock().unwrap().iter().filter(|c| c.status == ChangeStatus::Pending && hub.is_waiting(&c.id) && !decided.contains(&c.id)).cloned().collect();
                    for c in waiting {
                        let (approve, typed) = all(&c);
                        let _ = decide_as_operator(&self.state, hub, &c.id, approve, &typed, None);
                        decided.push(c.id);
                    }
                }
            }
        }
    }

    async fn approving(&self, tool: &str, arguments: Value) -> corelens_mcp::Outcome {
        tokio::time::timeout(
            Duration::from_secs(60),
            self.approving_through(&self.hub, tool, arguments),
        )
        .await
        .expect("the call ends")
    }

    /// Waits, while `calls` run, until the stored change's first device
    /// has `status`.
    async fn until_stored<F>(&self, calls: &mut F, id: &str, status: TargetStatus) -> Change
    where
        F: Future + Unpin,
        F::Output: std::fmt::Debug,
    {
        crate::test_wait::while_running(calls, &format!("change {id} to reach {status:?}"), || {
            Some(self.stored(id)).filter(|c| c.targets[0].status == status)
        })
        .await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn junos_a_second_change_to_a_device_waiting_on_its_timer_is_refused_at_proposal() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, first) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    assert_eq!(
        first.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        first.targets[0].message
    );
    let (shown, mark) = (lab.shown.lock().unwrap().len(), lab.dev.asked().len());
    let out = lab
        .approving("propose_config_change", junos_second_change())
        .await;
    assert!(
        out.is_error && out.text.contains(HELD) && out.text.contains(&first.id),
        "{}",
        out.text
    );
    assert_eq!(
        lab.dev.asked().len(),
        mark,
        "nothing was dialled: {:?}",
        lab.asked_since(mark)
    );
    assert!(
        lab.dev.unconfirmed(),
        "the waiting commit is confirmed by nobody"
    );
    assert_eq!(
        lab.shown.lock().unwrap().len(),
        shown,
        "nothing was put to the engineer"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_a_save_of_a_device_waiting_on_its_revert_timer_is_refused_at_proposal() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let startup = lab.dev.startup();
    let (_, first) = lab.propose_and(ios_failing_verification(), all).await;
    assert_eq!(
        first.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        first.targets[0].message
    );
    let mark = lab.dev.asked().len();
    let out = lab.approving("propose_save_config", save_sw1()).await;
    assert!(
        out.is_error && out.text.contains(HELD) && out.text.contains(&first.id),
        "{}",
        out.text
    );
    assert_eq!(
        lab.dev.asked().len(),
        mark,
        "nothing was dialled: {:?}",
        lab.asked_since(mark)
    );
    assert_eq!(
        lab.dev.startup(),
        startup,
        "the waiting change is not saved"
    );
}

// Held is read from the record, so the application opened again over the
// same database still refuses.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_a_device_waiting_on_its_timer_is_still_held() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, first) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    assert_eq!(
        first.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        first.targets[0].message
    );
    let reopened = ChangeHub::default();
    let mark = lab.dev.asked().len();
    let out = tokio::time::timeout(
        Duration::from_secs(60),
        lab.approving_through(&reopened, "propose_config_change", junos_second_change()),
    )
    .await
    .expect("the call ends");
    assert!(out.is_error && out.text.contains(HELD), "{}", out.text);
    assert_eq!(lab.dev.asked().len(), mark, "{:?}", lab.asked_since(mark));
    assert!(lab.dev.unconfirmed());
}

// The save was proposed before the change went to wait on its timer, and
// approved while it waited: approved, it wrote the waiting change to the
// startup configuration, which outlives the revert.
#[tokio::test(flavor = "multi_thread")]
async fn a_save_approved_while_the_device_waits_on_its_revert_timer_writes_nothing() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let startup = lab.dev.startup();
    let calls = async {
        tokio::join!(
            lab.call("propose_config_change", ios_failing_verification()),
            lab.call("propose_save_config", save_sw1())
        )
    };
    tokio::pin!(calls);
    let (change, save) =
        crate::test_wait::while_running(&mut calls, "the change and the save to be shown", || {
            let both = lab
                .shown
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.status == ChangeStatus::Pending && lab.hub.is_waiting(&c.id))
                .cloned()
                .collect::<Vec<_>>();
            let id = |kind: Kind| both.iter().find(|c| c.kind == kind).map(|c| c.id.clone());
            id(Kind::Change).zip(id(Kind::Save))
        })
        .await;
    decide_as_operator(
        &lab.state,
        &lab.hub,
        &change,
        vec![0],
        &["SW1".into()],
        None,
    )
    .unwrap();
    lab.until_stored(&mut calls, &change, TargetStatus::DeviceRollingBack)
        .await;
    let mark = lab.dev.asked().len();
    decide_as_operator(&lab.state, &lab.hub, &save, vec![0], &[], None).unwrap();
    let (_, saved) = calls.await;
    assert_eq!(
        lab.dev.startup(),
        startup,
        "the waiting change is not saved: {}",
        saved.text
    );
    let asked = lab.asked_since(mark);
    assert!(
        !asked
            .iter()
            .any(|a| a == "write memory" || a.contains("startup-config")),
        "{asked:?}"
    );
    let t = &lab.stored(&save).targets[0];
    assert_eq!(t.status, TargetStatus::SaveFailed, "{}", t.message);
    assert!(t.message.contains(HELD), "{}", t.message);
    assert!(lab.dev.unconfirmed(), "the revert timer still waits");
}

// Another administrator's change waits on the device's timer, which no
// record of Corelens's knows of: the push reads the timer's status first
// and sends nothing else, since its commit or its confirm would confirm
// theirs.
#[tokio::test(flavor = "multi_thread")]
async fn a_confirm_waiting_from_elsewhere_stops_an_approved_change_before_anything_is_written() {
    for (kind, args, status_read) in [
        (FakeKind::Junos, junos_second_change(), "show system commit"),
        (
            FakeKind::IosWithArchive,
            description_on_spare(),
            "show archive config rollback timer",
        ),
    ] {
        let lab = lab_as(kind).await;
        lab.dev.pending_confirm_elsewhere();
        let running = lab.dev.running();
        let out = lab.approving("propose_config_change", args).await;
        let c = store::list(&lab.state.db.lock().unwrap(), None, 1)
            .unwrap()
            .remove(0);
        let t = &c.targets[0];
        assert_eq!(
            t.status,
            TargetStatus::PushFailed,
            "{kind:?}: {} {}",
            t.message,
            out.text
        );
        assert!(
            t.message.starts_with("Nothing was changed") && t.message.contains(status_read),
            "{kind:?}: {}",
            t.message
        );
        let asked = past_the_trial(&lab.dev.asked(), &c);
        assert!(
            !asked.iter().any(|a| a.starts_with("configure")
                || a.starts_with("commit")
                || a.starts_with("copy")),
            "{kind:?}: only reads: {asked:?}"
        );
        assert!(
            asked.iter().any(|a| a == status_read),
            "{kind:?}: {asked:?}"
        );
        assert_eq!(lab.dev.running(), running);
        assert!(lab.dev.unconfirmed(), "{kind:?}: theirs still waits");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_with_a_revert_timer_waiting_from_elsewhere_writes_nothing() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    lab.dev.edit_running("ntp server 192.0.2.123");
    lab.dev.pending_confirm_elsewhere();
    let startup = lab.dev.startup();
    let out = lab.approving("propose_save_config", save_sw1()).await;
    let c = store::list(&lab.state.db.lock().unwrap(), None, 1)
        .unwrap()
        .remove(0);
    let t = &c.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::SaveFailed,
        "{} {}",
        t.message,
        out.text
    );
    assert!(
        t.message.contains("show archive config rollback timer"),
        "{}",
        t.message
    );
    assert!(
        !lab.dev.asked().iter().any(|a| a == "write memory"),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.startup(), startup);
}

// Corelens closed between the push and the confirm: the device's timer was
// running, and the record has to keep the device held and offer Read it
// now, rather than leave it Interrupted with nothing to settle it.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_cut_off_while_its_timer_ran_keeps_the_device_held_until_it_is_read() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, first) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    {
        let conn = lab.state.db.lock().unwrap();
        let mut c = store::get(&conn, &first.id).unwrap().unwrap();
        c.status = ChangeStatus::Running;
        c.targets[0].status = TargetStatus::Running;
        store::put(&conn, &c).unwrap();
        store::close_interrupted(&conn).unwrap();
    }
    let t = &lab.stored(&first.id).targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(t.message.contains("Read it now"), "{}", t.message);
    let reopened = ChangeHub::default();
    let out = tokio::time::timeout(
        Duration::from_secs(60),
        lab.approving_through(&reopened, "propose_config_change", junos_second_change()),
    )
    .await
    .expect("the call ends");
    assert!(out.is_error && out.text.contains(HELD), "{}", out.text);
    // Read, the device is settled and takes changes again.
    lab.dev.expire_confirm();
    let read = lab.read_back(&first.id, 0).await;
    assert_eq!(
        read.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        read.targets[0].message
    );
    let out = lab
        .approving("propose_config_change", junos_second_change())
        .await;
    assert!(!out.is_error, "{}", out.text);
}
