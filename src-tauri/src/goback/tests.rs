use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::TempDir;

use super::*;
use crate::db;
use crate::kept::tests::{
    kinds, left_by_the_version_before, projects, schema, setting, work_since, BEFORE, RUNNING,
};
use crate::licence::{Action, Licensing};
use crate::mcp::ledger;

fn v(text: &str) -> semver::Version {
    semver::Version::parse(text).unwrap()
}

/// Only an older version is one to go back to.
#[test]
fn an_older_version_is_accepted_and_the_same_or_a_newer_one_refused() {
    let running = v("2.32.0");
    for offered in ["2.31.0", "2.31.9", "2.9.0", "1.99.99", "0.1.0"] {
        assert!(older(&v(offered), &running), "{offered}");
    }
    // By their numbers, not as text.
    assert!(older(&v("2.9.0"), &v("2.10.0")));
    assert!(!older(&v("2.10.0"), &v("2.9.0")));
    // A release candidate of this version came before it.
    assert!(older(&v("2.32.0-rc.1"), &running));
    for offered in ["2.32.0", "2.32.1", "2.33.0", "3.0.0", "10.0.0"] {
        assert!(!older(&v(offered), &running), "{offered}");
    }
}

/// One file for the version running, at the host it is given, over TLS.
#[test]
fn the_previous_version_is_asked_in_the_file_kept_for_the_version_running() {
    assert_eq!(
        address("updates.example", "9.2.0").as_deref(),
        Some("https://updates.example/corelens-desktop-ai/before/9.2.0.json")
    );
    let url = tauri::Url::parse(&address("updates.example", "9.2.0").unwrap()).unwrap();
    assert_eq!(url.scheme(), "https");
    assert_eq!(url.host_str(), Some("updates.example"));
    assert_eq!(url.port(), None);
    assert_eq!(url.username(), "");
    assert_eq!(url.query(), None);
    assert_eq!(url.path(), "/corelens-desktop-ai/before/9.2.0.json");
    // Each version asks its own file, so a later release does not change
    // what an earlier one is told.
    assert_ne!(
        address("updates.example", "9.2.0"),
        address("updates.example", "9.2.1")
    );
    // A build that is no release's has no file kept for it, and nothing
    // that is not a version becomes part of an address.
    for other in [
        "9.2.0-rc.1",
        "9.2.0+local",
        "",
        "9.2",
        "../latest",
        "9.2.0/../x",
    ] {
        assert_eq!(address("updates.example", other), None, "{other:?}");
    }
}

/// The host is the one the update check asks, and the file sits in a
/// folder beside the one that check reads: the build's own configuration,
/// with the file's name changed and nothing else.
#[test]
fn the_address_is_the_update_address_with_only_the_file_s_name_changed() {
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).expect("tauri.conf.json");
    let endpoints = conf["plugins"]["updater"]["endpoints"]
        .as_array()
        .expect("endpoints");
    assert_eq!(endpoints.len(), 1, "one place to ask, and only one");
    let latest = endpoints[0].as_str().unwrap();
    let running = env!("CARGO_PKG_VERSION");
    let previous = address(HOST, running).expect("this build is a release's");
    assert_eq!(
        previous,
        format!("https://{HOST}/corelens-desktop-ai/before/{running}.json")
    );
    assert_eq!(
        latest.strip_suffix("latest.json"),
        previous.strip_suffix(&format!("before/{running}.json")),
        "the same host and the same folder"
    );
    assert!(latest.strip_suffix("latest.json").is_some());
    let url = tauri::Url::parse(&previous).unwrap();
    assert_eq!(
        (url.scheme(), url.host_str(), url.port()),
        ("https", Some(HOST), None)
    );
}

/// What the file names is offered only when it is older than the version
/// running; the same or a newer one is nothing to go back to, and a file
/// that names no version is said to be unreadable.
#[test]
fn the_file_s_version_is_offered_only_when_it_is_older() {
    let file = |version: &str| serde_json::json!({ "version": version, "platforms": {} });
    assert_eq!(
        named_in(&file("9.1.0"), "9.2.0"),
        Ok(Some("9.1.0".to_string()))
    );
    assert_eq!(
        named_in(&file("v9.1.4"), "9.2.0"),
        Ok(Some("9.1.4".to_string()))
    );
    assert_eq!(
        named_in(&file("9.9.0"), "9.10.0"),
        Ok(Some("9.9.0".to_string()))
    );
    for not_older in ["9.2.0", "9.2.1", "9.10.0", "10.0.0"] {
        assert_eq!(named_in(&file(not_older), "9.2.0"), Ok(None), "{not_older}");
    }
    for unreadable in [
        serde_json::json!({}),
        serde_json::json!({ "version": 9 }),
        serde_json::json!({ "version": "the latest" }),
        serde_json::json!("9.1.0"),
        serde_json::json!(null),
    ] {
        let why = named_in(&unreadable, "9.2.0").unwrap_err();
        assert!(why.contains("names no version that can be read"), "{why}");
    }
}

/// The copy is handed to a version that opens it as after any update, or
/// to one that runs on this version's data; never to one older than both.
#[test]
fn the_copy_is_not_handed_to_a_version_older_than_the_one_that_left_it() {
    // The usual case: the version that left the copy is the one gone back to.
    assert_eq!(copy_refused_for("9.1.0", Some("9.1.0")), None);
    assert_eq!(copy_refused_for("2.31.0", Some("2.31.0")), None);
    // A newer one than left it opens it as it would after an update.
    assert_eq!(copy_refused_for("2.30.9", Some("2.30.8")), None);
    // One that runs on the data as it is now runs on an earlier form too,
    // whoever left the copy.
    assert_eq!(copy_refused_for(OLDEST_THAT_RUNS_ON_THIS_DATA, None), None);
    assert_eq!(
        copy_refused_for(OLDEST_THAT_RUNS_ON_THIS_DATA, Some("9.1.0")),
        None
    );
    // Older than the version that left the copy, and too old to be known
    // to run on such data.
    assert_eq!(
        copy_refused_for("2.30.8", Some("2.31.0")).as_deref(),
        Some("The copy that is kept is your data as version 2.31.0 left it, and version 2.30.8 is older than that and cannot open it.")
    );
    assert_eq!(
        copy_refused_for("2.30.8", None).as_deref(),
        Some("The copy that is kept does not say which version left it, and version 2.30.8 is too old to be known to open it.")
    );
    assert!(copy_refused_for("not a version", Some("2.31.0")).is_some());
    assert!(copy_refused_for("2.30.8", Some("not a version")).is_some());
    // Wherever keeping the data is refused for being too old, the copy is
    // refused too unless the copy is no newer than that version.
    assert!(keep_refused("2.30.8").is_some());
}

/// Which versions have a part of their own for what is kept: every one
/// after the last without it.
#[test]
fn an_earlier_version_without_this_part_is_known() {
    assert!(!lists_what_is_kept(LAST_WITHOUT_THIS_PART));
    assert!(!lists_what_is_kept("2.30.9"));
    assert!(!lists_what_is_kept("v2.31.0"));
    assert!(lists_what_is_kept("2.31.1"));
    assert!(lists_what_is_kept("2.32.0"));
    assert!(lists_what_is_kept("3.0.0"));
    assert!(!lists_what_is_kept("not a version"));
}

/// The data as this version keeps it is left to a version only when that
/// version can run on it.
#[test]
fn the_data_is_left_as_it_is_only_for_a_version_that_can_run_on_it() {
    assert_eq!(keep_refused(OLDEST_THAT_RUNS_ON_THIS_DATA), None);
    assert_eq!(keep_refused("2.31.4"), None);
    assert_eq!(keep_refused("v2.31.0"), None);
    for older in ["2.30.9", "2.9.0", "1.0.0", "not a version", ""] {
        let why = keep_refused(older).expect(older);
        assert!(
            why.ends_with("cannot open the data as this version keeps it, so the data cannot be left as it is."),
            "{why}"
        );
    }
    // The schema this was last decided for. A new schema step is to be
    // looked at for whether the version named above can still run on the
    // data: one that only adds what it does not read leaves it as it is;
    // any other moves `OLDEST_THAT_RUNS_ON_THIS_DATA` to the version that
    // brings the step. Then this number follows.
    assert_eq!(
        db::SCHEMA_VERSION,
        41,
        "a schema step was added: decide whether {OLDEST_THAT_RUNS_ON_THIS_DATA} can still run on the data"
    );
}

#[test]
fn the_page_s_two_words_for_the_data_are_the_only_ones() {
    assert_eq!(Choice::named("keep"), Ok(Choice::Keep));
    assert_eq!(Choice::named("restore"), Ok(Choice::Restore));
    for other in ["", "Keep", "delete", "restore "] {
        assert!(Choice::named(other).is_err(), "{other:?}");
    }
}

/// Going back is refused while work runs, and the refusal names it.
#[test]
fn work_that_is_running_is_named_in_the_refusal() {
    assert_eq!(work_in_words(&[], false, 0, 0, 0), Vec::<String>::new());
    assert_eq!(refuse_while(&[]), Ok(()));

    let one = work_in_words(&["A crawl"], false, 0, 0, 0);
    assert_eq!(
        refuse_while(&one).unwrap_err(),
        "Corelens cannot go back to the previous version while work is running: a crawl. Stop it or let it finish, then try again."
    );
    // Only the article loses its capital.
    assert_eq!(
        work_in_words(&["A Meraki collection"], false, 0, 0, 0),
        ["a Meraki collection"]
    );
    let two = work_in_words(&["A collection"], true, 0, 0, 0);
    assert!(refuse_while(&two)
        .unwrap_err()
        .contains("while work is running: a collection and a diagnosis."));
    let all = work_in_words(&["A sweep", "A backup"], true, 1, 2, 1);
    assert_eq!(
        all,
        [
            "a sweep",
            "a backup",
            "a diagnosis",
            "a change being applied to a device",
            "2 changes being applied to controllers",
            "an answer the assistant is writing",
        ]
    );
    assert!(refuse_while(&all).unwrap_err().contains(
        "a sweep, a backup, a diagnosis, a change being applied to a device, 2 changes being applied to controllers and an answer the assistant is writing."
    ));
    assert_eq!(
        work_in_words(&[], false, 3, 1, 2),
        [
            "3 changes being applied to devices",
            "a change being applied to a controller",
            "2 answers the assistant is writing",
        ]
    );
}

/// An application state whose database is the file at `path`, as the
/// running application has it, with the vault unlocked.
fn state_on(path: &Path) -> AppState {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    *state.db.lock().unwrap() = db::open(path).unwrap();
    state
}

/// This version running on data the version before left: the copy kept
/// at its first start, and work done since.
fn running_since_an_update() -> (TempDir, PathBuf, AppState) {
    let (tmp, path) = left_by_the_version_before();
    let before = kept::before_opening(tmp.path(), &path, RUNNING, 5_000);
    assert!(
        matches!(before.outcome, kept::Outcome::Kept(_)),
        "{before:?}"
    );
    let state = state_on(&path);
    {
        let conn = state.db.lock().unwrap();
        kept::opened(&conn, RUNNING, before.another).unwrap();
        work_since(&conn);
    }
    (tmp, path, state)
}

fn stop(state: &AppState) {
    assert!(state
        .licence
        .stop_writes(&format!("going back to version {BEFORE}")));
}

/// The data left as it is: it says the earlier version has it, nothing
/// else of it is touched, and nothing is written while the installer runs.
#[test]
fn data_kept_as_it_is_goes_to_the_installer_untouched() {
    let (tmp, _path, state) = running_since_an_update();
    stop(&state);
    let mut during = None;
    let mut on_record = None;
    let done = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Keep,
        9_000,
        || {
            during = Some((
                state.licence.permit(Action::Save),
                state.vault_key.lock().unwrap().is_some(),
            ));
            on_record = kept::going(tmp.path());
            Ok(())
        },
    );
    assert_eq!(done, Ok(()));
    // The going-back was on record before the installer had the data.
    let on_record = on_record.expect("on record while the installer runs");
    assert_eq!(
        (
            on_record.from.as_str(),
            on_record.to.as_str(),
            on_record.stage,
            on_record.set_aside,
            on_record.digest,
            on_record.at_ms
        ),
        (RUNNING, BEFORE, kept::Stage::Handed, None, None, 9_000)
    );
    let (save, vault_open) = during.expect("the installer was run");
    assert!(
        save.unwrap_err().contains("going back to version 9.1.0"),
        "nothing is saved while the installer runs"
    );
    assert!(vault_open, "the vault is not touched when the data stays");
    let conn = state.db.lock().unwrap();
    assert_eq!(setting(&conn, kept::OPENED_BY).as_deref(), Some(BEFORE));
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert_eq!(kinds(&conn), ["first", "second", "third"]);
    assert_eq!(schema(&conn), Some(db::SCHEMA_VERSION));
    assert!(kept::status(tmp.path(), RUNNING).set_aside.is_empty());
    // Still stopped: the earlier version is taking over.
    assert!(state.licence.writes_stopped().is_some());
}

/// The installer does not take over with the data left as it is: the
/// data says this version has it again, and work goes on.
#[test]
fn a_failed_install_with_the_data_kept_leaves_everything_as_it_was() {
    let (tmp, _path, state) = running_since_an_update();
    stop(&state);
    let failed = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Keep,
        9_000,
        || {
            Err(
                "The installer was not allowed to run; it needs an administrator's approval."
                    .into(),
            )
        },
    )
    .unwrap_err();
    assert_eq!(
        failed,
        "The installer was not allowed to run; it needs an administrator's approval. Corelens is still version 9.2.0, and your data is as it was."
    );
    let conn = state.db.lock().unwrap();
    assert_eq!(setting(&conn, kept::OPENED_BY).as_deref(), Some(RUNNING));
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    drop(conn);
    assert_eq!(state.licence.writes_stopped(), None);
    assert_eq!(state.licence.permit(Action::Save), Ok(()));
    assert_eq!(
        kept::going(tmp.path()),
        None,
        "nothing is left on record for the next start to act on"
    );
}

/// The copy put back: the installer runs on the earlier data with the
/// database held, the vault's key out of memory and every write refused.
#[test]
fn the_copy_is_in_place_and_nothing_else_moves_while_the_installer_runs() {
    let (tmp, path, state) = running_since_an_update();
    stop(&state);
    let mut during = None;
    let mut on_record = None;
    let done = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Restore,
        9_000,
        || {
            // What another program would read from the file at this moment.
            let on_disk = rusqlite::Connection::open(&path).unwrap();
            during = Some((
                projects(&on_disk),
                kinds(&on_disk),
                state.licence.permit(Action::Edit),
                state.vault_key.lock().unwrap().is_none(),
                state.db.try_lock().is_err(),
            ));
            on_record = kept::going(tmp.path());
            Ok(())
        },
    );
    assert_eq!(done, Ok(()));
    // On record before the installer had the data: which file the data is
    // set aside in, and what the database's files held at that moment.
    let on_record = on_record.expect("on record while the installer runs");
    assert_eq!(
        (
            on_record.from.as_str(),
            on_record.to.as_str(),
            on_record.stage
        ),
        (RUNNING, BEFORE, kept::Stage::Handed)
    );
    assert_eq!(
        on_record.set_aside.as_deref(),
        Some("data-set-aside-from-9.2.0.db")
    );
    assert_eq!(on_record.digest.as_ref().map(String::len), Some(64));
    let (on_disk, record, edit, vault_out, held) = during.expect("the installer was run");
    assert_eq!(
        on_disk,
        ["p-old"],
        "the earlier data is what the file holds"
    );
    assert_eq!(record, ["first", "second", kept::RESTORED_KIND]);
    assert!(edit.unwrap_err().contains("going back to version 9.1.0"));
    assert!(
        vault_out,
        "the current data's key is not held over the earlier data"
    );
    assert!(held, "nothing else reads or writes the database meanwhile");

    let conn = state.db.lock().unwrap();
    assert_eq!(projects(&conn), ["p-old"]);
    assert_eq!(schema(&conn), Some(db::SCHEMA_VERSION - 1));
    assert!(ledger::verify(&conn, ledger::APP_CHAIN).unwrap().ok());
    drop(conn);
    let kept = kept::status(tmp.path(), RUNNING);
    assert_eq!(kept.set_aside.len(), 1);
    assert_eq!(kept.set_aside[0].file, "data-set-aside-from-9.2.0.db");
    assert!(kept.copy.is_some());
    assert!(state.licence.writes_stopped().is_some());
}

/// The earlier data holds fewer signatures than this version made in the
/// data set aside. Opened again after an update, it is signed as it is and
/// not reported as missing any: the application put it there when asked.
#[test]
fn data_put_back_when_asked_is_not_said_to_miss_signatures_after_the_next_update() {
    use crate::mcp::ledger_sign;
    let (tmp, path, state) = running_since_an_update();
    ledger_sign::checkpoint_all(&state, "unlock");
    ledger_sign::checkpoint_all(&state, "unlock");
    let key = state.vault_key.lock().unwrap().clone();
    stop(&state);
    let done = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Restore,
        9_000,
        || Ok(()),
    );
    assert_eq!(done, Ok(()));
    *state.db.lock().unwrap() = db::open(&path).unwrap();
    *state.vault_key.lock().unwrap() = key;
    ledger_sign::vault_opened(&state);
    ledger_sign::checkpoint_all(&state, "unlock");
    let check =
        crate::mcp::ledger_file::check_own(&state, &[ledger::APP_CHAIN.to_string()], None).unwrap();
    let app = &check.chains[0];
    assert_eq!(app.unsigned, None, "{app:?}");
    assert!(app.found.checkpoints > 0, "{app:?}");
}

/// The installer does not take over after the copy was put back: the data
/// set aside is the database again, its file is gone, the vault is open
/// as it was, work goes on, and the message says so.
#[test]
fn a_failed_install_after_a_restore_puts_the_data_back() {
    let (tmp, path, state) = running_since_an_update();
    stop(&state);
    let failed = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Restore,
        9_000,
        || {
            Err(
                "The previous version's installer could not be run: the request was declined."
                    .into(),
            )
        },
    )
    .unwrap_err();
    assert_eq!(
        failed,
        "The previous version's installer could not be run: the request was declined. Corelens is still version 9.2.0. Your data was put back as it was before you asked: nothing of it was lost, and the copy from before this version is still kept."
    );
    let conn = state.db.lock().unwrap();
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert_eq!(schema(&conn), Some(db::SCHEMA_VERSION));
    assert_eq!(kinds(&conn), ["first", "second", "third"]);
    assert!(ledger::verify(&conn, ledger::APP_CHAIN).unwrap().ok());
    assert_eq!(setting(&conn, kept::OPENED_BY).as_deref(), Some(RUNNING));
    let whole: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(whole, "ok");
    drop(conn);
    // The file on disk is that data too.
    assert_eq!(
        projects(&rusqlite::Connection::open(&path).unwrap()),
        ["p-new", "p-old"]
    );
    let kept = kept::status(tmp.path(), RUNNING);
    assert!(kept.set_aside.is_empty(), "{:?}", kept.set_aside);
    assert!(kept.copy.is_some_and(|c| c.restorable));
    assert!(state.vault_key.lock().unwrap().is_some());
    assert_eq!(state.licence.writes_stopped(), None);
    assert_eq!(state.licence.permit(Action::Edit), Ok(()));
    assert_eq!(
        kept::going(tmp.path()),
        None,
        "nothing is left on record for the next start to act on"
    );
    // And it can be asked again: the same file name is free.
    stop(&state);
    assert_eq!(
        hand_over(
            &state,
            tmp.path(),
            RUNNING,
            BEFORE,
            Choice::Restore,
            9_500,
            || Ok(())
        ),
        Ok(())
    );
    assert_eq!(
        kept::status(tmp.path(), RUNNING).set_aside[0].file,
        "data-set-aside-from-9.2.0.db"
    );
}

/// The installer does not take over and the data set aside cannot be put
/// back either: this version is not let work on the earlier data. Writes
/// stay stopped, the vault's key stays out of memory, the message names
/// the file, and the going-back stays on record so that the next start
/// puts the data back before anything opens it.
#[test]
fn data_that_cannot_be_put_back_after_a_failed_install_is_never_worked_on() {
    let (tmp, path, state) = running_since_an_update();
    stop(&state);
    let failed = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Restore,
        9_000,
        || {
            kept::PUT_BACK_FAILS.with(|f| f.set(true));
            Err("The installer was not allowed to run.".into())
        },
    )
    .unwrap_err();
    kept::PUT_BACK_FAILS.with(|f| f.set(false));
    assert!(
        failed.starts_with("The installer was not allowed to run. The data as it was could not be put back either (the file could not be read). It is whole in the file "),
        "{failed}"
    );
    assert!(failed.contains("data-set-aside-from-9.2.0.db"), "{failed}");
    assert!(
        failed.ends_with("Close Corelens and start it again: it is put back then, before anything opens your data. Until then nothing is saved."),
        "{failed}"
    );
    assert!(state.licence.writes_stopped().is_some());
    assert!(state.licence.permit(Action::Save).is_err());
    assert!(state.vault_key.lock().unwrap().is_none());
    assert_eq!(projects(&state.db.lock().unwrap()), ["p-old"]);
    let on_record = kept::going(tmp.path()).expect("still on record");
    assert_eq!(on_record.stage, kept::Stage::Restoring);
    // The person closes the application and starts it again.
    std::mem::forget(state);
    let note = kept::at_start(tmp.path(), &path, RUNNING, 10_000).expect("it is said");
    assert_eq!(note.what, kept::What::DataPutBack);
    assert_eq!(projects(&db::open(&path).unwrap()), ["p-new", "p-old"]);
    assert!(kept::status(tmp.path(), RUNNING).set_aside.is_empty());
}

/// The same when it is the restore itself that fails with the copy in
/// place: no installer is run, and nothing is saved on the earlier data.
#[test]
fn a_restore_that_cannot_be_undone_leaves_writes_stopped_and_the_vault_closed() {
    let (tmp, path, state) = running_since_an_update();
    let copy = kept::status(tmp.path(), RUNNING).copy.expect("the copy");
    // The copy cannot take the ledger's record of the restore.
    rusqlite::Connection::open(&copy.path)
        .unwrap()
        .execute_batch("DROP TABLE ledger_body;")
        .unwrap();
    stop(&state);
    let mut ran = false;
    kept::PUT_BACK_FAILS.with(|f| f.set(true));
    let failed = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Restore,
        9_000,
        || {
            ran = true;
            Ok(())
        },
    )
    .unwrap_err();
    kept::PUT_BACK_FAILS.with(|f| f.set(false));
    assert!(!ran, "no installer is run");
    assert!(
        failed.starts_with(
            "The copy could not be put back: the restore could not be put on record in the ledger"
        ),
        "{failed}"
    );
    assert!(
        failed.contains(
            "could not be put back either (the file could not be read); it is whole in the file "
        ),
        "{failed}"
    );
    assert!(failed.ends_with("Until then nothing is saved."), "{failed}");
    assert!(state.licence.writes_stopped().is_some());
    assert!(state.licence.permit(Action::Edit).is_err());
    assert!(
        state.vault_key.lock().unwrap().is_none(),
        "the current data's key is not given back over the earlier data"
    );
    assert_eq!(
        kept::going(tmp.path()).map(|g| g.stage),
        Some(kept::Stage::Restoring)
    );
    std::mem::forget(state);
    let note = kept::at_start(tmp.path(), &path, RUNNING, 10_000).expect("it is said");
    assert_eq!(note.what, kept::What::DataPutBack);
    assert_eq!(projects(&db::open(&path).unwrap()), ["p-new", "p-old"]);
}

/// The copy is not handed to a version that is older than the one that
/// left it and too old to be known to open it: nothing is touched and no
/// installer is run.
#[test]
fn the_copy_is_not_put_back_for_a_version_that_cannot_open_it() {
    let (tmp, _path, state) = running_since_an_update();
    stop(&state);
    let mut ran = false;
    let refused = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        "2.30.8",
        Choice::Restore,
        9_000,
        || {
            ran = true;
            Ok(())
        },
    )
    .unwrap_err();
    assert_eq!(
        refused,
        "The copy that is kept is your data as version 9.1.0 left it, and version 2.30.8 is older than that and cannot open it. Nothing was changed."
    );
    assert!(!ran);
    assert_eq!(projects(&state.db.lock().unwrap()), ["p-new", "p-old"]);
    assert!(state.vault_key.lock().unwrap().is_some());
    assert_eq!(state.licence.writes_stopped(), None);
    assert!(kept::status(tmp.path(), RUNNING).set_aside.is_empty());
    assert_eq!(kept::going(tmp.path()), None);
}

/// Deleting a kept file is on record in the ledger of the data in use:
/// which file it was, how large, and where the ledger stood in it. The
/// file was the only place the records made in that data were.
#[test]
fn deleting_a_kept_file_is_on_record_in_the_ledger() {
    let (tmp, _path, state) = running_since_an_update();
    let copy = kept::copy_file(tmp.path()).expect("the copy");
    let bytes = std::fs::metadata(kept::folder(tmp.path()).join(&copy))
        .unwrap()
        .len();
    let described = kept::described(tmp.path(), &copy);
    kept::delete_copy(tmp.path()).unwrap();
    note_deleted(&state, "The copy was deleted.", described);
    let conn = state.db.lock().unwrap();
    let records = ledger::records(&conn, ledger::APP_CHAIN).unwrap();
    let (_, kind, actor, body) = records.last().expect("a record");
    assert_eq!(kind, kept::DELETED_KIND);
    assert_eq!(actor, ledger::ENGINEER);
    assert_eq!(body["what"], "The copy was deleted.");
    assert_eq!(body["file"], copy.as_str());
    assert_eq!(body["bytes"], bytes);
    // The copy held the two records the version before had made.
    assert_eq!(body["head"]["seq"], 2);
    assert_eq!(body["head"]["hash"].as_str().map(str::len), Some(64));
    assert_eq!(body["folder"], "before-update, in the data folder");
    assert!(ledger::verify(&conn, ledger::APP_CHAIN).unwrap().ok());
}

/// Both deletions read what the file held before it is gone, and put the
/// deletion on record once it is; neither does so for a refusal.
#[test]
fn a_deletion_describes_the_file_first_and_records_it_after() {
    let source = crate::source_scan::text(include_str!("../goback.rs"));
    for (head, deletes) in [
        ("pub fn kept_copy_delete(", "kept::delete_copy(&data_dir)?;"),
        (
            "pub fn set_aside_delete(",
            "kept::delete_set_aside(&data_dir, &file)?;",
        ),
    ] {
        let rest = &source[source.find(head).unwrap_or_else(|| panic!("{head}"))..];
        let body = &rest[..rest.find("\n}\n").expect("the end of the command")];
        let at = |part: &str| {
            body.find(part)
                .unwrap_or_else(|| panic!("{part} is not in:\n{body}"))
        };
        let order = [
            at("not_while_going()?;"),
            at("kept::described("),
            at(deletes),
            at("note_deleted("),
        ];
        let mut sorted = order;
        sorted.sort_unstable();
        assert_eq!(order, sorted, "{head}");
    }
}

/// With no copy to put back nothing is touched and the installer is not
/// run.
#[test]
fn a_restore_with_nothing_to_put_back_runs_no_installer() {
    let (tmp, _path, state) = running_since_an_update();
    kept::delete_copy(tmp.path()).unwrap();
    stop(&state);
    let mut ran = false;
    let refused = hand_over(
        &state,
        tmp.path(),
        RUNNING,
        BEFORE,
        Choice::Restore,
        9_000,
        || {
            ran = true;
            Ok(())
        },
    )
    .unwrap_err();
    assert_eq!(
        refused,
        "There is no copy of the data from before this version to put back."
    );
    assert!(!ran);
    assert_eq!(projects(&state.db.lock().unwrap()), ["p-new", "p-old"]);
    assert!(state.vault_key.lock().unwrap().is_some());
    assert_eq!(state.licence.writes_stopped(), None);
}

/// Why the copy is not offered for putting back: there is none, it is
/// another version's, or the application is read-only.
#[test]
fn the_copy_is_offered_only_when_it_is_this_version_s_and_the_application_may_write() {
    let (tmp, _path, mut state) = running_since_an_update();
    let kept = kept::status(tmp.path(), RUNNING);
    assert_eq!(restore_refused(&state, &kept), None);

    // Another version's copy.
    let other = kept::status(tmp.path(), "9.3.0");
    assert_eq!(
        restore_refused(&state, &other).as_deref(),
        Some("The copy that is kept is from before version 9.2.0 first opened the data, not this version.")
    );

    // Read-only: going back is not refused, putting the copy back is.
    state.licence = Arc::new(Licensing::trial_over());
    let refused = restore_refused(&state, &kept).expect("refused while read-only");
    assert!(refused.contains("read-only"), "{refused}");
    assert!(
        refused.contains("so it cannot put an earlier copy of the data back"),
        "{refused}"
    );

    // No copy, and one that could not be made.
    state.licence = Arc::new(Licensing::permitting());
    kept::delete_copy(tmp.path()).unwrap();
    let none = kept::status(tmp.path(), RUNNING);
    assert_eq!(
        restore_refused(&state, &none).as_deref(),
        Some("There is no copy of the data from before this version first opened it.")
    );
    let missed = kept::Kept {
        missed: Some(kept::Missed {
            opened_by: RUNNING.into(),
            at_ms: 1,
            why: "there is not enough room on the disk: it needs 26.0 MB and 1.0 MB is free".into(),
        }),
        ..none
    };
    assert_eq!(
        restore_refused(&state, &missed).as_deref(),
        Some("No copy of the data was kept before this version first opened it: there is not enough room on the disk: it needs 26.0 MB and 1.0 MB is free.")
    );
}

/// What the page is told, in the names it reads.
#[test]
fn what_was_found_and_what_is_kept_serialise_for_the_page() {
    let (tmp, _path, state) = running_since_an_update();
    let kept = kept::status(tmp.path(), RUNNING);
    let status = Status {
        current: RUNNING.into(),
        restore_refused: restore_refused(&state, &kept),
        kept,
    };
    let found = PreviousCheck {
        current: "9.2.0".into(),
        previous: Some(Previous {
            version: "9.1.0".into(),
            notes: Some("What changed.".into()),
            date: None,
            keep_refused: Some("no".into()),
            restore_refused: Some("nor that".into()),
            lists_what_is_kept: false,
        }),
        kept: status.clone(),
    };
    let json = serde_json::to_value(&found).unwrap();
    assert_eq!(json["current"], "9.2.0");
    assert_eq!(json["previous"]["version"], "9.1.0");
    assert_eq!(json["previous"]["keepRefused"], "no");
    assert_eq!(json["previous"]["restoreRefused"], "nor that");
    assert_eq!(json["previous"]["listsWhatIsKept"], false);
    assert!(json["previous"]["date"].is_null());
    // What is kept comes with the answer, in the names it has by itself.
    assert_eq!(json["kept"], serde_json::to_value(&status).unwrap());
    assert_eq!(json["kept"]["copy"]["openedBy"], RUNNING);
    let none = PreviousCheck {
        current: "9.2.0".into(),
        previous: None,
        kept: status.clone(),
    };
    assert!(serde_json::to_value(&none).unwrap()["previous"].is_null());

    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["current"], RUNNING);
    assert!(json["restoreRefused"].is_null());
    assert_eq!(json["copy"]["openedBy"], RUNNING);
    assert_eq!(json["copy"]["leftBy"], BEFORE);
    assert_eq!(json["copy"]["restorable"], true);
    assert!(json["copy"]["whyNot"].is_null());
    assert!(json["putBack"].is_null());
    assert!(json["note"].is_null());
    assert!(json["copy"]["path"].as_str().unwrap().ends_with(".db"));
    assert_eq!(json["setAside"], serde_json::json!([]));
    assert_eq!(json["setAsideAs"], "data-set-aside-from-9.2.0.db");
    assert!(json["folder"].as_str().unwrap().ends_with("before-update"));
    assert!(json["missed"].is_null());
}

/// The plugin's errors, as a person going back is told them.
#[test]
fn what_went_wrong_is_said_of_the_previous_version() {
    use tauri_plugin_updater::Error as E;
    assert_eq!(
        said(
            E::TargetsNotFound(vec!["linux-x86_64-deb".into(), "linux-x86_64".into()]),
            At::Asking
        ),
        "The previous version has no build for this platform (linux-x86_64-deb, linux-x86_64)."
    );
    assert_eq!(
        said(E::TargetNotFound("linux-x86_64".into()), At::Asking),
        "The previous version has no build for this platform (linux-x86_64)."
    );
    // A file that names one version and an installer signed as another.
    assert_eq!(
        said(
            E::SignedVersionMismatch {
                signed: "9.0.0".into(),
                announced: "9.1.0".into()
            },
            At::Downloading
        ),
        "The installer offered as version 9.1.0 was signed as version 9.0.0, so it was not installed."
    );
    assert!(said(E::MissingSignedVersion, At::Downloading).ends_with("so it was not installed."));
    assert!(said(E::SignatureUtf8("not base64".into()), At::Installing)
        .contains("does not match Corelens's key, so it was not installed"));
    let refused = said(
        E::Network("Download request failed with status: 403 Forbidden".into()),
        At::Downloading,
    );
    assert!(
        refused.starts_with("The previous version could not be downloaded (403 Forbidden)."),
        "{refused}"
    );
    assert!(
        refused.contains("ask the publisher for the installer"),
        "{refused}"
    );
    // The hosts a firewall has to let through, and nothing about this
    // copy being let in: the installer is a public file.
    assert!(
        refused.contains(
            "GitHub: github.com, which hands the download on to a host under githubusercontent"
        ),
        "{refused}"
    );
    assert!(
        !refused.contains("api.") && !refused.contains("let in"),
        "{refused}"
    );
    assert_eq!(
        said(
            E::Io(std::io::Error::other("the request was declined")),
            At::Installing
        ),
        "The previous version's installer could not be run: the request was declined."
    );
    // The address not reached reads as it does for an update check.
    assert_eq!(
        said(E::Network("connection refused".into()), At::Asking),
        format!("{HOST} could not be reached: connection refused")
    );
}

/// Nothing kept is deleted while a going-back is under way, and it can be
/// called off only while it has changed nothing.
#[test]
fn one_going_back_at_a_time_nothing_deleted_under_it_and_called_off_only_early() {
    // The one test that sets these marks, so no other can find them set.
    assert_eq!(not_while_going(), Ok(()));
    assert_eq!(
        call_off().unwrap_err(),
        "Corelens is not going back to the previous version."
    );
    let under = Under::way().expect("the first");
    assert_eq!(
        Under::way().err().as_deref(),
        Some("Corelens is already going back to the previous version.")
    );
    assert!(not_while_going()
        .unwrap_err()
        .contains("nothing that is kept is deleted or put back until that has ended"));

    // While it asks and downloads it can be called off, and what waits
    // beside the download is told at once, also when the calling-off came
    // before the wait began.
    let call = may_be_called_off();
    assert_eq!(call_off(), Ok(()));
    let told = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), call.told.notified())
                .await
                .is_ok()
        });
    assert!(told, "the download's wait is ended by the calling-off");
    // A calling-off that was accepted is honoured, even one that came as
    // the download ended.
    assert_eq!(
        past_calling_off().unwrap_err(),
        "Going back was called off. Nothing was changed."
    );

    // One that was not called off goes on, and from then on cannot be.
    let _call = may_be_called_off();
    assert_eq!(past_calling_off(), Ok(()));
    let late = call_off().unwrap_err();
    assert!(
        late.starts_with("Going back is past its download and can no longer be called off"),
        "{late}"
    );
    assert_eq!(past_calling_off(), Ok(()), "nothing was accepted late");

    // However it ends, nothing is left to call off.
    let _call = may_be_called_off();
    drop(under);
    assert_eq!(not_while_going(), Ok(()));
    assert_eq!(
        call_off().unwrap_err(),
        "Corelens is not going back to the previous version."
    );
    assert!(Under::way().is_ok());
}

/// A server on this machine that answers every request with what
/// `answer` gives for its path, and keeps the head of each request.
fn a_host_answering(
    answer: impl Fn(&str) -> String + Send + 'static,
) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let heads = seen.clone();
    std::thread::spawn(move || {
        for line in listener.incoming() {
            let Ok(mut line) = line else { return };
            let mut asked = Vec::new();
            let mut buf = [0u8; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                match line.read(&mut buf) {
                    Ok(n) if n > 0 => asked.extend_from_slice(&buf[..n]),
                    _ => break,
                }
            }
            let head = String::from_utf8_lossy(&asked).into_owned();
            let path = head.split(' ').nth(1).unwrap_or_default().to_string();
            heads.lock().unwrap().push(head);
            let _ = line.write_all(answer(&path).as_bytes());
        }
    });
    (format!("http://{address}"), seen)
}

/// An answer with a status line, headers and a body, the line then closed.
fn answer(status: &str, headers: &[(&str, &str)], body: &str) -> String {
    let mut text = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text + "\r\n" + body
}

/// The client the commands ask with, let speak to this machine without
/// TLS and past any proxy.
fn client() -> reqwest::Client {
    asking(reqwest::Client::builder().no_proxy(), false).unwrap()
}

const FILE: &str = r#"{"version":"9.1.0","notes":"What changed.","platforms":{}}"#;

/// The file is read with one request that carries no credential, and a file
/// that is not there is "none", in so many words.
#[tokio::test]
async fn the_file_is_read_with_one_request_and_no_credential() {
    let (host, seen) = a_host_answering(|path| match path {
        "/corelens-desktop-ai/before/9.2.0.json" => {
            answer("200 OK", &[("Content-Type", "application/json")], FILE)
        }
        _ => answer("404 Not Found", &[], "<html>no such page</html>"),
    });
    let at = |path: &str| reqwest::Url::parse(&format!("{host}{path}")).unwrap();
    let found = read_file(&client(), at("/corelens-desktop-ai/before/9.2.0.json"))
        .await
        .unwrap()
        .expect("the file");
    assert_eq!(found["version"], "9.1.0");
    assert_eq!(named_in(&found, "9.2.0"), Ok(Some("9.1.0".to_string())));
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "one request");
        let head = seen[0].to_lowercase();
        assert!(
            head.starts_with("get /corelens-desktop-ai/before/9.2.0.json http/1.1\r\n"),
            "{head}"
        );
        assert!(head.contains("accept: application/json\r\n"), "{head}");
        assert!(
            head.contains("user-agent: corelens-desktop-ai\r\n"),
            "{head}"
        );
        for never in ["authorization", "cookie", "bearer"] {
            assert!(!head.contains(never), "{head}");
        }
    }
    // No file is kept for this version: there is none to go back to.
    assert_eq!(
        read_file(&client(), at("/corelens-desktop-ai/before/9.3.0.json")).await,
        Ok(None)
    );
}

/// Only "no such file" means there is none. A filtering proxy's refusal,
/// too many requests, a server's failure: each is said as what it is, and
/// is never read as "there is no earlier version".
#[tokio::test]
async fn an_answer_that_is_not_the_file_is_never_read_as_none() {
    let (host, _seen) = a_host_answering(|path| {
        let status = match path {
            "/403" => "403 Forbidden",
            "/429" => "429 Too Many Requests",
            "/500" => "500 Internal Server Error",
            "/503" => "503 Service Unavailable",
            "/204" => "204 No Content",
            "/301" => "301 Moved Permanently",
            _ => "404 Not Found",
        };
        answer(
            status,
            &[],
            if path == "/204" {
                ""
            } else {
                "<html>blocked</html>"
            },
        )
    });
    for (path, code) in [
        ("/403", "403 Forbidden"),
        ("/429", "429 Too Many Requests"),
        ("/500", "500 Internal Server Error"),
        ("/503", "503 Service Unavailable"),
        ("/204", "204 No Content"),
        ("/301", "301 Moved Permanently"),
    ] {
        let said = read_file(
            &client(),
            reqwest::Url::parse(&format!("{host}{path}")).unwrap(),
        )
        .await
        .expect_err(path);
        assert!(
            said.starts_with(&format!(
                "127.0.0.1 answered {code} and not the file that names the previous version, so it is not known whether there is one."
            )),
            "{said}"
        );
        assert!(!said.contains("no earlier version"), "{said}");
    }
    // A page where the file should be, and a file too large to be one.
    let (host, _seen) = a_host_answering(|path| match path {
        "/page" => answer("200 OK", &[], "<html>sign in to continue</html>"),
        _ => answer("200 OK", &[], &"x".repeat(FILE_LIMIT + 1)),
    });
    let at = |path: &str| reqwest::Url::parse(&format!("{host}{path}")).unwrap();
    let said = read_file(&client(), at("/page")).await.unwrap_err();
    assert_eq!(
        said,
        "127.0.0.1 answered with something that is not an update file, so nothing is offered."
    );
    let said = read_file(&client(), at("/large")).await.unwrap_err();
    assert_eq!(
        said,
        "127.0.0.1 answered with more than an update file holds, so it was not read."
    );
    // Nobody there at all.
    let gone = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/x", listener.local_addr().unwrap())
    };
    let said = read_file(&client(), reqwest::Url::parse(&gone).unwrap())
        .await
        .unwrap_err();
    assert_eq!(
        said,
        "127.0.0.1 could not be reached. Check this computer's connection and try again."
    );
}

/// An answer that sends the request on is followed to the same host and
/// to no other: the file is read from the update address or not at all.
#[tokio::test]
async fn the_request_is_not_followed_to_another_host() {
    let (elsewhere, seen_elsewhere) = a_host_answering(|_| answer("200 OK", &[], FILE));
    let there = format!("{elsewhere}/corelens-desktop-ai/before/9.2.0.json");
    let (host, _seen) = a_host_answering(move |path| match path {
        "/moved-away" => answer("302 Found", &[("Location", &there)], ""),
        "/moved-here" => answer("302 Found", &[("Location", "/here.json")], ""),
        "/here.json" => answer("200 OK", &[], FILE),
        _ => answer("404 Not Found", &[], ""),
    });
    let at = |path: &str| reqwest::Url::parse(&format!("{host}{path}")).unwrap();
    let said = read_file(&client(), at("/moved-away")).await.unwrap_err();
    assert_eq!(
        said,
        "127.0.0.1 sent the request on to another address, which is not followed. Nothing was read."
    );
    assert!(
        seen_elsewhere.lock().unwrap().is_empty(),
        "nothing was asked of the other host"
    );
    let found = read_file(&client(), at("/moved-here")).await.unwrap();
    assert_eq!(found.expect("the file")["version"], "9.1.0");
}

/// What the two commands are made of is held by the tests above; that the
/// commands use it, in the order that makes it hold, is held here, on
/// their own text.
#[test]
fn the_commands_use_the_address_the_comparator_and_the_signature_s_rule() {
    let source = crate::source_scan::text(include_str!("../goback.rs"));
    let body = |head: &str| {
        let rest = &source[source.find(head).unwrap_or_else(|| panic!("{head}"))..];
        rest[..rest.find("\n}\n").expect("the end of the function")].to_string()
    };
    let at = |text: &str, part: &str| {
        text.find(part)
            .unwrap_or_else(|| panic!("{part} is not in:\n{text}"))
    };
    let in_order = |text: &str, parts: &[&str]| {
        let found: Vec<usize> = parts.iter().map(|part| at(text, part)).collect();
        let mut sorted = found.clone();
        sorted.sort_unstable();
        assert_eq!(found, sorted, "out of order: {parts:?}");
    };

    let ask = body("async fn ask(app: &AppHandle)");
    in_order(
        &ask,
        &[
            // The one address, for the version running.
            "address(HOST, running)",
            // The plugin is given that address and no other.
            ".endpoints(vec![asked.parse()",
            // An older version, and only an older one.
            ".version_comparator(|running, offered| older(&offered.version, &running))",
            // The window is not hidden before the installer has started.
            ".on_before_exit(|| {})",
            // Read by this side, with a client that carries no credential.
            "read_file(&asking(reqwest::Client::builder(), true)?, asked)",
            "named_in(&file, running)?",
            // And only as a file that is not vouched for by itself.
            ".restore_update(file)",
            "update.version == named",
        ],
    );
    assert!(
        !ask.contains(".check()"),
        "nothing of the plugin's asks an address"
    );
    // No request here is given a credential: not the asking, not the
    // reading of the file, not the download. The installer is a public
    // file, and its signature decides whether it is installed.
    let read = body("async fn read_file(");
    for (name, text) in [("ask", &ask), ("read_file", &read), ("goback.rs", &source)] {
        for never in [
            "AUTHORIZATION",
            "Bearer",
            ".headers",
            "option_env!",
            "env::var",
        ] {
            assert!(!text.contains(never), "{name} has {never}");
        }
    }

    let check = body("pub async fn previous_version_check(\n    app: AppHandle");
    in_order(
        &check,
        &["crate::policy::permit_going_back()?;", "ask(&app)"],
    );

    let go = body("pub async fn go_back(\n    app: AppHandle");
    in_order(
        &go,
        &[
            // The policy before anything else.
            "crate::policy::permit_going_back()?;",
            "Choice::named(&data)?",
            // One at a time, and never over running work.
            "Under::way()?",
            "refuse_while(&work_now(&app))?",
            // Asked again, and only the version the person was shown.
            "ask(&app).await?",
            "update.version != version",
            ".download(",
            // Nothing is changed before the download has ended whole.
            "past_calling_off()",
            "stop_writes(",
            "crate::licence::wind_down_now(&app)",
            "hand_over(",
            ".install(&installer)",
        ],
    );
    assert_eq!(
        go.split(") -> CmdResult<()> {\n")
            .nth(1)
            .and_then(|statements| statements.lines().next())
            .map(str::trim),
        Some("crate::policy::permit_going_back()?;"),
        "the policy is the first thing asked"
    );
    assert!(!go.contains("download_and_install"), "{go}");
    // Cut short with the copy perhaps in the data's place, nothing is
    // saved over it: writes are let go on only where the data was kept.
    let cut_short = &go[at(&go, "Err(e) => {")..];
    in_order(
        cut_short,
        &[
            "Choice::Keep => {",
            "state.licence.resume_writes();",
            "Choice::Restore => Err(",
        ],
    );
    assert_eq!(cut_short.matches("resume_writes").count(), 1, "{cut_short}");
}
