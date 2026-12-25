//! A capture compared with a fake device: what is asked, what is held and
//! where, what is written and when, and each refusal before any login.

use std::path::Path;
use std::time::Duration;

use corelens_discover::capture::{history, run_backups, ShowPlan};
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::Secret;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::mcp::fake_device::{FakeDevice, PASSWORD};

/// Project `p1` open, with a backup folder of its own and nothing held.
struct Desk {
    state: AppState,
    root: tempfile::TempDir,
    held: Held,
}

fn desk_with(unlocked: bool) -> Desk {
    let state = crate::mcp::roundtrip::app_state_as("SW1", unlocked);
    let root = tempfile::tempdir().unwrap();
    crate::db::set_project_setting(
        &state.db.lock().unwrap(),
        "p1",
        "backupFolder",
        Some(root.path().to_str().unwrap()),
    )
    .unwrap();
    Desk {
        state,
        root,
        held: Held::new(),
    }
}

fn desk() -> Desk {
    desk_with(true)
}

/// A backup of the fake device into `root`, as the app takes one: the name
/// of the file it wrote.
async fn back_up(
    root: &Path,
    port: u16,
    stamp: &str,
    kinds: Vec<BackupKind>,
    show: &[&str],
) -> (String, bool) {
    let options = BackupOptions {
        root: root.to_path_buf(),
        kinds,
        ssh: SshOptions {
            port,
            ..SshOptions::default()
        },
        show: (!show.is_empty()).then(|| ShowPlan {
            commands: show.iter().map(|c| c.to_string()).collect(),
            paging: corelens_discover::showcmd::Paging::Auto,
        }),
        ..BackupOptions::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let run = run_backups(
        vec![BackupTarget {
            ssh_port: None,
            telnet_port: None,
            address: "127.0.0.1".into(),
            name: "SW1".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        Credentials {
            username: "reader".into(),
            password: Secret::new(PASSWORD),
            enable_password: None,
        },
        options,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        stamp.into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    drain.await.unwrap();
    assert_eq!(run.saved.len(), 1, "{:?}", run.failed);
    let file = Path::new(&run.saved[0].path)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    (file, run.saved[0].unchanged)
}

/// The form's part of a comparison: the saved login, SSH, the fake's port.
fn asked(filename: &str, port: u16) -> CompareLiveInput {
    CompareLiveInput {
        telnet_port: None,
        device: "SW1".into(),
        filename: filename.into(),
        address: "127.0.0.1".into(),
        site: None,
        credential_id: Some("cred-1".into()),
        port,
        transport: None,
        paging: None,
        file_pattern: None,
    }
}

/// Nothing typed: the saved login is the one used.
fn nothing_typed() -> CredentialInput {
    CredentialInput {
        username: String::new(),
        password: String::new(),
        enable_password: None,
    }
}

fn typed(password: &str) -> CredentialInput {
    CredentialInput {
        username: "reader".into(),
        password: password.into(),
        enable_password: None,
    }
}

/// Every file under `root`, by its path from there.
fn files_under(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// The captures under `root`: every file but the note of which were kept
/// from a comparison.
fn captures_under(root: &Path) -> Vec<String> {
    files_under(root)
        .into_iter()
        .filter(|f| f.ends_with(".txt"))
        .collect()
}

/// The records of p1's chain made by a comparison, in order, after the
/// chain is checked whole.
fn ledger_of(state: &AppState) -> Vec<(String, serde_json::Value)> {
    use crate::mcp::ledger;
    let conn = state.db.lock().unwrap();
    let chain = ledger::project_chain("p1");
    assert!(
        ledger::verify(&conn, &chain).unwrap().broken.is_none(),
        "the chain verifies"
    );
    ledger::records(&conn, &chain)
        .unwrap()
        .into_iter()
        .filter(|r| r.1.starts_with("capture_compare."))
        .map(|r| (r.1, r.3))
        .collect()
}

/// Every value of every table of the database, as text.
fn database_text(state: &AppState) -> String {
    let conn = state.db.lock().unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .flatten()
        .collect();
    let mut out = String::new();
    for table in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns {
                use rusqlite::types::ValueRef;
                match row.get_ref(i).unwrap() {
                    ValueRef::Text(t) => out.push_str(&String::from_utf8_lossy(t)),
                    ValueRef::Blob(b) => out.push_str(&String::from_utf8_lossy(b)),
                    _ => {}
                }
                out.push('\n');
            }
        }
    }
    out
}

/// A line no capture and no record holds until the device is changed.
const CHANGED: &str = "ntp server 192.0.2.50";

/// The whole of it: a capture against the device as it is now, nothing
/// written by the comparing, the record in the ledger without the answer,
/// and Keep writing one more ordinary capture.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capture_is_compared_with_the_device_and_written_only_when_kept() {
    let device = FakeDevice::start().await;
    let d = desk();
    let root = d.root.path();
    let (first, _) = back_up(
        root,
        device.port,
        "20260101-000000",
        vec![BackupKind::Running],
        &[],
    )
    .await;
    let before = files_under(root);
    assert_eq!(before.len(), 1, "{before:?}");

    // Unchanged since the backup: the comparison says so.
    let same = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "20260102-000000".into(),
        "p1".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("the device was asked: {e}"));
    assert_eq!((same.diff.added, same.diff.removed), (0, 0));

    // Changed on the device since: the line is in the comparison.
    device.edit_running(CHANGED);
    let now = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "20260102-000100".into(),
        "p1".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("the device was asked: {e}"));
    // The line it gained, and the size IOS prints over its configuration,
    // which is another number now.
    assert_eq!((now.diff.added, now.diff.removed), (2, 1));
    let shown = serde_json::to_string(&now.diff).unwrap();
    assert!(
        shown.contains(CHANGED),
        "the line the device gained is shown"
    );
    assert!(shown.contains("Current configuration"), "{shown}");
    assert_eq!(
        (
            now.device.as_str(),
            now.filename.as_str(),
            now.name.as_str(),
            now.address.as_str(),
            now.kind,
        ),
        ("SW1", first.as_str(), "SW1", "127.0.0.1", "running-config")
    );
    assert_eq!(now.commands, ["show running-config"]);
    assert_eq!(now.stamp, "20260102-000100");
    assert_ne!(same.id, now.id);
    // Reached over SSH, with nothing to note on the way.
    assert_eq!((now.over, now.notes.len()), ("ssh", 0));

    // Nothing was written: not a file, and not a value in the database.
    assert_eq!(files_under(root), before, "comparing wrote a file");
    assert!(
        !database_text(&d.state).contains(CHANGED),
        "what the device answered is in the database"
    );
    // One answer is held, the newest; the job's slot is free again.
    assert_eq!(d.held.len(), 1);
    assert!(!d.state.jobs.is_running(crate::jobs::Kind::CompareLive));

    // The record: who was asked what, and how it ended. Not the answer.
    let records = ledger_of(&d.state);
    let kinds: Vec<&str> = records.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "capture_compare.started",
            "capture_compare.ended",
            "capture_compare.started",
            "capture_compare.ended"
        ]
    );
    let started = &records[2].1;
    assert_eq!(started["device"], "SW1 (127.0.0.1)");
    assert_eq!(started["capture"], first.as_str());
    assert_eq!(started["kind"], "running-config");
    assert_eq!(started["commands"], json!(["show running-config"]));
    assert_eq!(started["transport"], "ssh");
    assert!(
        started["login"].to_string().contains("reader"),
        "the login by its label: {started}"
    );
    assert_eq!(records[3].1["status"], "finished");
    assert_eq!(records[3].1["over"], "ssh");
    let all = records
        .iter()
        .map(|r| r.1.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    for canary in [CHANGED, PASSWORD, "GigabitEthernet1/0/1"] {
        assert!(!all.contains(canary), "{canary} is in the ledger: {all}");
    }

    // The answer held before this one was let go when this one came.
    let gone = keep_in(&d.state, &d.held, &same.id, "p1").unwrap_err();
    assert!(gone.contains("no longer held"), "{gone}");
    assert_eq!(files_under(root), before);

    // Kept: one more capture of SW1, named and filed as a backup's own.
    let kept = keep_in(&d.state, &d.held, &now.id, "p1").unwrap();
    assert_eq!(kept.device, "SW1");
    assert_eq!(
        kept.file,
        "20260102-000100-running-config-SW1-127.0.0.1-2026-01-02.txt"
    );
    assert!(!kept.unchanged, "the device had changed");
    let text = std::fs::read_to_string(&kept.path).unwrap();
    assert!(text.contains(CHANGED) && text.contains("hostname SW1"));
    assert_eq!(kept.bytes, text.len());
    assert_eq!(captures_under(root).len(), 2);
    // Noted as kept from a comparison: one more capture, and no run.
    assert_eq!(
        corelens_discover::compare::list_runs(root)
            .into_iter()
            .map(|r| r.stamp)
            .collect::<Vec<_>>(),
        ["20260101-000000"]
    );
    assert_eq!(d.held.len(), 0, "kept, so no longer held");
    let rows = history(root, "SW1");
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (
            rows[0].file.as_str(),
            rows[0].kind.as_deref(),
            rows[0].previous.as_deref(),
            rows[0].changed,
            rows[0].not_again,
        ),
        (
            kept.file.as_str(),
            Some("running-config"),
            Some(first.as_str()),
            Some(true),
            None
        )
    );
    let records = ledger_of(&d.state);
    let last = records.last().unwrap();
    assert_eq!(last.0, "capture_compare.kept");
    assert_eq!(last.1["kept"], kept.file.as_str());
    assert_eq!(last.1["capture"], first.as_str());
    assert!(!last.1.to_string().contains(CHANGED));
    // Kept once: the same answer is not written twice.
    assert!(keep_in(&d.state, &d.held, &now.id, "p1").is_err());
    assert_eq!(captures_under(root).len(), 2);

    // An ordinary capture: the next backup finds it as the one before, and
    // finds the device unchanged since.
    let (_, unchanged) = back_up(
        root,
        device.port,
        "20260103-000000",
        vec![BackupKind::Running],
        &[],
    )
    .await;
    assert!(
        unchanged,
        "the backup after did not take the kept capture for its last"
    );
}

/// Show commands are asked again from the capture's own list, and compared
/// by the rule two such captures are: whole, so the line that says when
/// each was taken is the difference between two that are otherwise alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_show_commands_capture_is_compared_by_asking_its_own_commands() {
    let device = FakeDevice::start().await;
    let d = desk();
    let root = d.root.path();
    let (first, _) = back_up(
        root,
        device.port,
        "20260101-000000",
        Vec::new(),
        &["show version", "show ip arp"],
    )
    .await;
    let asked_before = device.asked().len();
    let now = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "20260102-000000".into(),
        "p1".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("the device was asked: {e}"));
    assert_eq!(now.kind, "show-commands");
    assert_eq!(now.commands, ["show version", "show ip arp"]);
    let sent: Vec<String> = device.asked()[asked_before..]
        .iter()
        .filter(|c| c.starts_with("show "))
        .cloned()
        .collect();
    assert_eq!(sent, ["show version", "show ip arp"]);
    assert_eq!((now.diff.added, now.diff.removed), (1, 1));
    assert_eq!(files_under(root).len(), 1);

    let kept = keep_in(&d.state, &d.held, &now.id, "p1").unwrap();
    assert!(kept.file.contains("20260102-000000-show-commands-SW1"));
    let rows = history(root, "SW1");
    assert_eq!(
        (rows.len(), rows[0].kind.as_deref(), rows[0].not_again),
        (2, Some("show-commands"), None)
    );
}

/// Each refusal comes before any login is read or anything is dialled:
/// the fake device hears from nobody, the ledger gains no record, and
/// nothing is held.
#[tokio::test]
async fn what_is_refused_is_refused_before_the_device_is_dialled() {
    let device = FakeDevice::start().await;
    let d = desk();
    let root = d.root.path();
    let (first, _) = back_up(
        root,
        device.port,
        "20260101-000000",
        vec![BackupKind::Running],
        &[],
    )
    .await;
    let dialled = device.connections();
    let refused = |input: CompareLiveInput, typed: CredentialInput, project: &'static str| {
        let (state, held) = (&d.state, &d.held);
        async move {
            compare_in(
                state,
                held,
                input,
                typed,
                "20260102-000000".into(),
                project.into(),
            )
            .await
            .err()
            .expect("it was refused")
        }
    };

    // Telnet while the policy has it off, in either spelling a backup takes.
    crate::policy::hold_for_test(json!({ "telnet": "off" }));
    for word in ["telnet", "sshThenTelnet"] {
        let why = refused(
            CompareLiveInput {
                transport: Some(word.into()),
                ..asked(&first, device.port)
            },
            nothing_typed(),
            "p1",
        )
        .await;
        assert!(why.contains("Telnet is turned off"), "{word}: {why}");
    }
    crate::policy::hold_for_test(json!({}));

    // A capture that lists a command that is not a read: refused whole.
    let dir = root.join("SW1");
    let listed = corelens_discover::showcmd::render(
        "SW1",
        "127.0.0.1",
        "20260101-000100",
        &[
            corelens_discover::showcmd::Section {
                command: "show version".into(),
                output: "an answer".into(),
                rejected: false,
            },
            corelens_discover::showcmd::Section {
                command: "reload".into(),
                output: "an answer".into(),
                rejected: false,
            },
        ],
    );
    let with_reload = "20260101-000100-show-commands-SW1-127.0.0.1-2026-01-01.txt";
    std::fs::write(dir.join(with_reload), listed).unwrap();
    let why = refused(asked(with_reload, device.port), nothing_typed(), "p1").await;
    assert!(
        why.starts_with("Nothing was run. Only commands that read are allowed")
            && why.contains("`reload`"),
        "{why}"
    );

    // A capture that lists more commands than a device is asked again at
    // once, every one of them a read: refused for that, in its own words
    // and not as something the device answered.
    let many: Vec<corelens_discover::showcmd::Section> = (0..=MAX_REREAD_COMMANDS)
        .map(|i| corelens_discover::showcmd::Section {
            command: format!("show vlan id {}", i + 1),
            output: "an answer".into(),
            rejected: false,
        })
        .collect();
    let too_many = "20260101-000150-show-commands-SW1-127.0.0.1-2026-01-01.txt";
    std::fs::write(
        dir.join(too_many),
        corelens_discover::showcmd::render("SW1", "127.0.0.1", "20260101-000150", &many),
    )
    .unwrap();
    let why = refused(asked(too_many, device.port), nothing_typed(), "p1").await;
    assert!(
        why.contains(&format!(
            "more than the {MAX_REREAD_COMMANDS} commands a device is asked again at once"
        )) && why.contains("Nothing was sent")
            && !why.contains("The device answered"),
        "{why}"
    );
    // Its row in the device's history says so, so no button is offered.
    assert_eq!(
        history(root, "SW1")
            .iter()
            .find(|r| r.file == too_many)
            .map(|r| r.not_again),
        Some(Some(NotAgain::TooManyCommands))
    );

    // A capture of a project other than the one open.
    let why = refused(asked(&first, device.port), nothing_typed(), "p2").await;
    assert!(
        why.contains("a project other than the one that is open"),
        "{why}"
    );

    // A path that leaves the backup folder, by the device or by the file.
    let outside = d
        .root
        .path()
        .parent()
        .unwrap()
        .join(format!("outside-the-folder-{}.txt", std::process::id()));
    std::fs::write(&outside, "hostname NOT-YOURS\n").unwrap();
    let name = outside.file_name().unwrap().to_string_lossy().to_string();
    for (dev, file) in [
        ("..", name.clone()),
        ("SW1", format!("../../{name}")),
        ("SW1/../..", name.clone()),
    ] {
        let why = refused(
            CompareLiveInput {
                device: dev.into(),
                filename: file.clone(),
                ..asked(&first, device.port)
            },
            nothing_typed(),
            "p1",
        )
        .await;
        assert!(!why.contains("NOT-YOURS"), "{dev} {file}: {why}");
    }
    std::fs::remove_file(&outside).ok();

    // A session's log and a file that says no kind have no command to ask.
    let session = "20260101-000200-session-SW1-127.0.0.1-2026-01-01.txt";
    std::fs::write(dir.join(session), "SW1#show clock\n").unwrap();
    std::fs::write(dir.join("notes.txt"), "by hand\n").unwrap();
    let why = refused(asked(session, device.port), nothing_typed(), "p1").await;
    assert!(why.contains("log of a terminal session"), "{why}");
    let why = refused(asked("notes.txt", device.port), nothing_typed(), "p1").await;
    assert!(why.contains("does not say what kind"), "{why}");

    // No login chosen and none typed.
    let why = refused(
        CompareLiveInput {
            credential_id: None,
            ..asked(&first, device.port)
        },
        nothing_typed(),
        "p1",
    )
    .await;
    assert!(why.contains("There is no login to use"), "{why}");

    // Something that is not an address, and a stamp that is not one.
    let why = refused(
        CompareLiveInput {
            address: "127.0.0.1 -oProxyCommand=x".into(),
            ..asked(&first, device.port)
        },
        nothing_typed(),
        "p1",
    )
    .await;
    assert!(why.contains("not an address"), "{why}");
    let why = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "yesterday".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("a stamp of another shape is refused");
    assert!(why.contains("not a moment"), "{why}");

    assert_eq!(
        device.connections(),
        dialled,
        "a refused comparison dialled"
    );
    assert!(ledger_of(&d.state).is_empty(), "{:?}", ledger_of(&d.state));
    // No saved login was opened for a refused comparison, so none is
    // noted as used for one.
    assert!(
        !database_text(&d.state).contains(PURPOSE),
        "a login is noted as used for a comparison that was refused"
    );
    assert_eq!(d.held.len(), 0);
    assert!(!d.state.jobs.is_running(crate::jobs::Kind::CompareLive));
}

/// One at a time, and Stop ends it: the answer under way is given up, the
/// slot is free, nothing is held or written, and the ledger says stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_ends_a_comparison_and_holds_nothing() {
    let device = FakeDevice::start().await;
    let d = Arc::new(desk());
    let (first, _) = back_up(
        d.root.path(),
        device.port,
        "20260101-000000",
        vec![BackupKind::Running],
        &[],
    )
    .await;
    let before = files_under(d.root.path());
    device.hold("show running-config");
    let held_before = device.held("show running-config");
    let running = {
        let (d, input) = (Arc::clone(&d), asked(&first, device.port));
        tokio::spawn(async move {
            compare_in(
                &d.state,
                &d.held,
                input,
                nothing_typed(),
                "20260102-000000".into(),
                "p1".into(),
            )
            .await
            .map(|c| c.id)
        })
    };
    // The device has the question and is keeping its answer back.
    for _ in 0..1200 {
        if device.held("show running-config") > held_before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        device.held("show running-config") > held_before,
        "the device was never asked"
    );
    let jobs = d.state.jobs.list();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].kind, crate::jobs::Kind::CompareLive);

    // A second one meanwhile is refused, and dials nothing.
    let dialled = device.connections();
    let second = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "20260102-000001".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("one comparison at a time");
    assert!(second.contains("already running"), "{second}");
    assert_eq!(device.connections(), dialled);

    assert!(d.state.jobs.cancel_id(jobs[0].id), "Stop found the job");
    let stopped = tokio::time::timeout(Duration::from_secs(60), running)
        .await
        .expect("Stop ended it without waiting for the device")
        .unwrap()
        .expect_err("a stopped comparison has no result");
    assert!(stopped.contains("was stopped"), "{stopped}");
    device.unhold("show running-config");

    assert_eq!(d.held.len(), 0);
    assert_eq!(files_under(d.root.path()), before);
    assert!(!d.state.jobs.is_running(crate::jobs::Kind::CompareLive));
    let records = ledger_of(&d.state);
    let said: Vec<(&str, Option<&str>)> = records
        .iter()
        .map(|r| (r.0.as_str(), r.1["status"].as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("capture_compare.started", None),
            ("capture_compare.ended", Some("cancelled"))
        ]
    );
    assert_eq!(records[1].1["over"], "ssh", "stopped after it was dialled");

    // And the next one runs.
    let next = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "20260102-000002".into(),
        "p1".into(),
    )
    .await;
    assert!(next.is_ok(), "{:?}", next.err());
}

/// A login typed to be tried, refused by the device, with the project's
/// saved one used instead: the comparison is made, and says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_typed_login_that_was_refused_is_said_with_the_one_used() {
    let device = FakeDevice::start().await;
    let d = desk();
    let (first, _) = back_up(
        d.root.path(),
        device.port,
        "20260101-000000",
        vec![BackupKind::Running],
        &[],
    )
    .await;
    let compared = |login: CredentialInput, saved: Option<&str>, stamp: &str| {
        compare_in(
            &d.state,
            &d.held,
            CompareLiveInput {
                credential_id: saved.map(str::to_string),
                ..asked(&first, device.port)
            },
            login,
            stamp.to_string(),
            "p1".into(),
        )
    };
    let got = compared(typed("not-the-fixture-password"), None, "20260102-000000")
        .await
        .unwrap_or_else(|e| panic!("the saved login was taken: {e}"));
    let said = got.login_refused.expect("the refusal is said");
    assert_eq!(
        (said.refused.label.as_deref(), said.refused.user.as_str()),
        (None, "reader")
    );
    assert!(
        said.used.label.as_deref().is_some_and(|l| !l.is_empty()) && !said.used.user.is_empty(),
        "{said:?}"
    );
    // The saved login chosen and taken: nothing to say.
    let got = compared(nothing_typed(), Some("cred-1"), "20260102-000001")
        .await
        .unwrap_or_else(|e| panic!("the device was asked: {e}"));
    assert_eq!(got.login_refused, None);
}

/// What goes wrong at the device is told in words, each for its own
/// reason; the ledger says which, and never what the device printed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_comparison_that_fails_says_why_in_words() {
    let device = FakeDevice::start().await;
    let d = desk();
    let (first, _) = back_up(
        d.root.path(),
        device.port,
        "20260101-000000",
        vec![BackupKind::Running],
        &[],
    )
    .await;
    let before = files_under(d.root.path());

    // The device answers the command with an error.
    device.refuse("show running-config");
    let why = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "20260102-000000".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("an error is not a configuration");
    assert!(why.starts_with("The device answered an error"), "{why}");

    // Nothing listens at the address.
    let closed = {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    };
    let why = compare_in(
        &d.state,
        &d.held,
        asked(&first, closed),
        nothing_typed(),
        "20260102-000001".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("nothing answered");
    assert!(why.starts_with("The device was not reached"), "{why}");

    let records = ledger_of(&d.state);
    let said: Vec<(Option<&str>, Option<&str>)> = records
        .iter()
        .filter(|r| r.0 == "capture_compare.ended")
        .map(|r| (r.1["status"].as_str(), r.1["reason"].as_str()))
        .collect();
    assert_eq!(
        said,
        [
            (Some("failed"), Some("device answered an error")),
            (Some("failed"), Some("not reached"))
        ]
    );
    for r in records.iter().filter(|r| r.0 == "capture_compare.ended") {
        assert_eq!(r.1["over"], "ssh", "{}", r.1);
    }
    assert!(!why.contains(TELNET_TRIED), "telnet was never tried: {why}");
    // In the words the terminal uses, with no number of the system's.
    assert!(
        why.contains("Nothing is listening for SSH at 127.0.0.1")
            && !why.contains("os error")
            && !why.contains("could not reach"),
        "{why}"
    );
    let all = records
        .iter()
        .map(|r| r.1.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!all.contains("Invalid input"), "the device's words: {all}");
    assert_eq!(d.held.len(), 0);
    assert_eq!(files_under(d.root.path()), before);

    // A login the device refuses, with no saved login to fall back on: the
    // vault is locked, so only what was typed is offered.
    let locked = desk_with(false);
    std::fs::create_dir_all(locked.root.path().join("SW1")).unwrap();
    std::fs::copy(
        d.root.path().join("SW1").join(&first),
        locked.root.path().join("SW1").join(&first),
    )
    .unwrap();
    let fresh = FakeDevice::start().await;
    let why = compare_in(
        &locked.state,
        &locked.held,
        CompareLiveInput {
            credential_id: None,
            ..asked(&first, fresh.port)
        },
        typed("not-the-fixture-password"),
        "20260102-000002".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("a refused login");
    assert!(why.starts_with("The device refused the login"), "{why}");
    // A saved login chosen while the vault is locked: said, and not dialled.
    let dialled = fresh.connections();
    let why = compare_in(
        &locked.state,
        &locked.held,
        asked(&first, fresh.port),
        nothing_typed(),
        "20260102-000003".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("a locked vault");
    assert!(why.contains("vault is locked"), "{why}");
    assert_eq!(fresh.connections(), dialled);
    assert!(!locked.state.jobs.is_running(crate::jobs::Kind::CompareLive));
}

/// Keeping is refused for another project's answer, and what stops a
/// capture being written leaves the answer held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keep_writes_only_this_projects_answer() {
    let device = FakeDevice::start().await;
    let d = desk();
    let (first, _) = back_up(
        d.root.path(),
        device.port,
        "20260101-000000",
        vec![BackupKind::Running],
        &[],
    )
    .await;
    let now = compare_in(
        &d.state,
        &d.held,
        CompareLiveInput {
            telnet_port: None,
            file_pattern: Some("{site}_{device}_{stamp}_{kind}".into()),
            site: Some("HQ".into()),
            ..asked(&first, device.port)
        },
        nothing_typed(),
        "20260102-000000".into(),
        "p1".into(),
    )
    .await
    .unwrap();
    let before = files_under(d.root.path());

    let why = keep_in(&d.state, &d.held, &now.id, "p2").unwrap_err();
    assert!(
        why.contains("a project other than the one that is open"),
        "{why}"
    );
    assert_eq!(d.held.len(), 1);
    assert_eq!(files_under(d.root.path()), before);

    // The form's pattern and the device's site name the kept file, as they
    // name a backup's.
    let kept = keep_in(&d.state, &d.held, &now.id, "p1").unwrap();
    assert_eq!(kept.file, "HQ_SW1_20260102-000000_running-config.txt");
    assert!(
        kept.unchanged,
        "the same configuration as the backup before"
    );
    assert_eq!(captures_under(d.root.path()).len(), 2);

    // Closing the project lets go of what is held.
    let again = compare_in(
        &d.state,
        &d.held,
        asked(&first, device.port),
        nothing_typed(),
        "20260102-000100".into(),
        "p1".into(),
    )
    .await
    .unwrap();
    assert_eq!(d.held.len(), 1);
    d.held.forget_all();
    assert!(keep_in(&d.state, &d.held, &again.id, "p1").is_err());
    assert_eq!(captures_under(d.root.path()).len(), 2);
}

/// A switch that answers telnet only: the fixture's login, then a
/// privileged prompt, `show running-config` and nothing else. Counts the
/// connections made to it.
async fn telnet_switch() -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const IAC: u8 = 255;
    async fn line(socket: &mut tokio::net::TcpStream) -> Option<String> {
        let mut seen = Vec::new();
        let mut buf = [0u8; 512];
        while !seen.contains(&b'\n') {
            let n = socket.read(&mut buf).await.ok()?;
            if n == 0 {
                return None;
            }
            seen.extend_from_slice(&buf[..n]);
        }
        // Options the client answered with are not part of the line.
        let mut text = Vec::new();
        let mut i = 0;
        while i < seen.len() {
            if seen[i] == IAC && i + 2 < seen.len() {
                i += 3;
            } else {
                text.push(seen[i]);
                i += 1;
            }
        }
        Some(String::from_utf8_lossy(&text).trim().to_string())
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&connections);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                // WILL ECHO, WILL SUPPRESS-GO-AHEAD, as a switch opens.
                let _ = socket.write_all(&[IAC, 251, 1, IAC, 251, 3]).await;
                let _ = socket
                    .write_all(b"\r\nUser Access Verification\r\n\r\nUsername: ")
                    .await;
                let Some(user) = line(&mut socket).await else {
                    return;
                };
                let _ = socket.write_all(b"\r\nPassword: ").await;
                let Some(password) = line(&mut socket).await else {
                    return;
                };
                if user != "reader" || password != PASSWORD {
                    let _ = socket
                        .write_all(b"\r\n% Login invalid\r\n\r\nUsername: ")
                        .await;
                    let _ = line(&mut socket).await;
                    return;
                }
                let prompt = "SW1#";
                let _ = socket.write_all(format!("\r\n{prompt}").as_bytes()).await;
                while let Some(command) = line(&mut socket).await {
                    let body = match command.as_str() {
                        "terminal length 0" | "terminal width 0" => String::new(),
                        "show running-config" => TELNET_CONFIG.replace('\n', "\r\n"),
                        other => format!(
                            "              ^\r\n% Invalid input detected at '^' marker: {other}\r\n"
                        ),
                    };
                    let _ = socket
                        .write_all(format!("{command}\r\n{body}{prompt}").as_bytes())
                        .await;
                }
            });
        }
    });
    (port, connections)
}

/// What the telnet switch holds as its running configuration.
const TELNET_CONFIG: &str = "Building configuration...\n\nCurrent configuration : 96 bytes\n!\nhostname SW1\n!\ninterface GigabitEthernet1/0/1\n description uplink\n!\nend\n";

/// The form's part of a comparison over telnet alone, on the switch's port.
fn asked_over_telnet(filename: &str, port: u16) -> CompareLiveInput {
    CompareLiveInput {
        transport: Some("telnet".into()),
        ..asked(filename, port)
    }
}

/// A comparison that goes over telnet says so, where a backup says it in
/// its notes: in the result, in the ledger's record of how it ended, and
/// in the words of one that failed after the login had been sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_comparison_over_telnet_says_it_was_telnet() {
    let (port, connections) = telnet_switch().await;
    let d = desk();
    let root = d.root.path();
    // A capture of that switch, as a backup would have filed it, one line
    // short of what the switch holds now.
    let (path, _) = corelens_discover::capture::write_capture(
        root,
        "SW1",
        "127.0.0.1",
        "20260101-000000",
        BackupKind::Running,
        &TELNET_CONFIG.replace(" description uplink\n", ""),
    )
    .unwrap();
    let first = path.file_name().unwrap().to_string_lossy().to_string();
    let before = files_under(root);

    let now = compare_in(
        &d.state,
        &d.held,
        asked_over_telnet(&first, port),
        nothing_typed(),
        "20260102-000000".into(),
        "p1".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("the device was asked over telnet: {e}"));
    assert_eq!(now.over, "telnet");
    // Telnet was chosen on the form, not fallen back to: nothing to note.
    assert!(now.notes.is_empty(), "{:?}", now.notes);
    assert_eq!(now.commands, ["show running-config"]);
    assert!(
        serde_json::to_string(&now.diff)
            .unwrap()
            .contains("description uplink"),
        "the line the switch gained is shown"
    );
    assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(files_under(root), before, "comparing wrote a file");
    // The page is told: the field is in what the command answers.
    let answered = serde_json::to_value(&now).unwrap();
    assert_eq!(answered["over"], "telnet");
    assert_eq!(answered["notes"], json!([]));

    let records = ledger_of(&d.state);
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(
        records[0].1["transport"], "telnet",
        "what the form asked for"
    );
    assert_eq!(
        (
            records[1].1["status"].as_str(),
            records[1].1["over"].as_str()
        ),
        (Some("finished"), Some("telnet")),
        "how the device was reached: {}",
        records[1].1
    );

    // A login the switch refuses over telnet was sent in clear text all
    // the same: the failure says telnet was tried, and so does the ledger.
    // The vault is locked, so only what was typed is offered.
    let locked = desk_with(false);
    std::fs::create_dir_all(locked.root.path().join("SW1")).unwrap();
    std::fs::copy(&path, locked.root.path().join("SW1").join(&first)).unwrap();
    let why = compare_in(
        &locked.state,
        &locked.held,
        CompareLiveInput {
            credential_id: None,
            ..asked_over_telnet(&first, port)
        },
        typed("not-the-fixture-password"),
        "20260102-000001".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("a refused login");
    assert!(
        why.starts_with("The device refused the login") && why.ends_with(TELNET_TRIED),
        "{why}"
    );
    let records = ledger_of(&locked.state);
    let ended = &records.last().unwrap().1;
    assert_eq!(
        (
            ended["status"].as_str(),
            ended["reason"].as_str(),
            ended["over"].as_str()
        ),
        (Some("failed"), Some("login refused"), Some("telnet")),
        "{ended}"
    );
    assert_eq!(locked.held.len(), 0);
}

/// How a failed asking was dialled is told from what was heard of it:
/// telnet where telnet alone was asked for or was fallen back to, and
/// nothing where it was stopped before any dialling. What is heard is
/// shown on the job strip as it is said, and a backup's note is kept.
#[test]
fn what_is_heard_of_an_asking_says_how_the_device_was_dialled() {
    use corelens_discover::crawl::Transport;
    let mut along = Along::default();
    // Stopped before the device was dialled, whatever the form asked for.
    for asked in [Transport::Ssh, Transport::Telnet, Transport::SshThenTelnet] {
        assert_eq!(along.dialled_over(asked), None);
    }
    along.dialled = true;
    assert_eq!(along.dialled_over(Transport::Ssh), Some("ssh"));
    assert_eq!(along.dialled_over(Transport::Telnet), Some("telnet"));
    // SSH answered, or refused the login: telnet was not tried.
    assert_eq!(along.dialled_over(Transport::SshThenTelnet), Some("ssh"));
    // Nothing answered on SSH: the note is said before telnet is dialled.
    along.note(TRYING_TELNET.to_string());
    along.note(TRYING_TELNET.to_string());
    assert_eq!(along.notes, [TRYING_TELNET], "each note once");
    assert_eq!(along.dialled_over(Transport::SshThenTelnet), Some("telnet"));
    // Another note is no telnet.
    let mut other = Along {
        login_refused: None,
        notes: vec!["asked over SNMP".into()],
        dialled: true,
    };
    assert_eq!(other.dialled_over(Transport::SshThenTelnet), Some("ssh"));
    other.note(TRYING_TELNET.to_string());
    assert_eq!(other.dialled_over(Transport::SshThenTelnet), Some("telnet"));

    // Heard as it is said: the note is kept for the result and shown on
    // the job strip by the device's address, as a backup shows it; a
    // second factor waited for is shown and not kept; the rest is neither.
    let mut heard = Along::default();
    assert_eq!(
        heard.hear(BackupEvent::Note {
            address: "192.0.2.10".into(),
            text: TRYING_TELNET.into(),
        }),
        Some(format!("192.0.2.10: {TRYING_TELNET}"))
    );
    assert_eq!(
        heard.hear(BackupEvent::Ssh(SshProgress::AwaitingSecondFactor {
            host: "192.0.2.10".into(),
            message: "approve the sign-in".into(),
        })),
        Some("Waiting for a second factor at 192.0.2.10".to_string())
    );
    assert_eq!(
        heard.hear(BackupEvent::Ssh(SshProgress::Connecting {
            host: "192.0.2.10".into(),
        })),
        None
    );
    assert_eq!(heard.hear(BackupEvent::Started { devices: 1 }), None);
    assert_eq!(heard.notes, [TRYING_TELNET]);
}
