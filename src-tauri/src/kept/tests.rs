use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OpenFlags};
use tempfile::TempDir;

use super::*;
use crate::db;
use crate::licence::marker::{self, Marker};
use crate::mcp::ledger;

/// The version running in these tests, and the one before it.
pub(crate) const RUNNING: &str = "9.2.0";
pub(crate) const BEFORE: &str = "9.1.0";
/// An install id as the trial's marker writes one.
const INSTALL: &str = "0123456789abcdef0123456789abcdef";

fn read_only(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

pub(crate) fn setting(conn: &Connection, key: &str) -> Option<String> {
    db::all_settings(conn).unwrap().get(key).cloned()
}

/// The schema version a database holds.
pub(crate) fn schema(conn: &Connection) -> Option<i64> {
    schema_of(conn)
}

pub(crate) fn projects(conn: &Connection) -> Vec<String> {
    let mut q = conn.prepare("SELECT id FROM projects ORDER BY id").unwrap();
    let ids = q.query_map([], |r| r.get(0)).unwrap();
    ids.collect::<rusqlite::Result<_>>().unwrap()
}

fn add_project(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, ?2, 1, 1)",
        params![id, format!("Example {id}")],
    )
    .unwrap();
}

fn note(conn: &Connection, kind: &str) {
    ledger::append(
        conn,
        ledger::APP_CHAIN,
        &ledger::Record {
            at_ms: 1,
            kind: kind.into(),
            project_id: None,
            actor: ledger::CORELENS.into(),
            body: serde_json::json!({ "what": kind }),
        },
    )
    .unwrap();
}

pub(crate) fn kinds(conn: &Connection) -> Vec<String> {
    ledger::records(conn, ledger::APP_CHAIN)
        .unwrap()
        .into_iter()
        .map(|(_, kind, _, _)| kind)
        .collect()
}

fn integrity(conn: &Connection) -> String {
    conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap()
}

fn held_marker(conn: &Connection) -> Option<(String, Marker)> {
    match marker::DbPlace(conn).read() {
        marker::Read::Present(text) => marker::open("database", &text),
        _ => None,
    }
}

/// A data folder whose database is as the version before left it: the
/// schema one step behind, one project, two ledger records, the trial's
/// marker, that version named as the last seen, and no record of which
/// version opened it. The database is closed.
pub(crate) fn left_by_the_version_before() -> (TempDir, PathBuf) {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join(db::DB_FILE);
    let conn = db::open(&path).unwrap();
    add_project(&conn, "p-old");
    note(&conn, "first");
    note(&conn, "second");
    marker::DbPlace(&conn)
        .write(&marker::seal(
            "database",
            INSTALL,
            Marker {
                first: 1_000,
                latest: 2_000,
            },
        ))
        .unwrap();
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(BEFORE)).unwrap();
    // As the version before left the schema: without this version's step.
    conn.execute_batch(&format!(
        "DROP INDEX IF EXISTS idx_projects_workspace; UPDATE schema_info SET version = {};",
        db::SCHEMA_VERSION - 1
    ))
    .unwrap();
    drop(conn);
    (tmp, path)
}

/// The start of `running` on that folder: the copy, then the database
/// opened for use and written down as opened. Gives the connection.
fn start(tmp: &TempDir, path: &Path, running: &str, now_ms: i64) -> (Before, Connection) {
    let before = before_opening(tmp.path(), path, running, now_ms);
    let conn = db::open(path).unwrap();
    opened(&conn, running, before.another).unwrap();
    (before, conn)
}

/// The words of a restore that changed nothing; any other kind of failure
/// is not what the test is about.
fn unchanged(refused: RestoreError) -> String {
    match refused {
        RestoreError::Unchanged(why) => why,
        other => panic!("the data was to be as it was: {other:?}"),
    }
}

fn kept_copy(before: &Before) -> KeptCopy {
    match &before.outcome {
        Outcome::Kept(copy) => copy.clone(),
        other => panic!("a copy was to be kept: {other:?}"),
    }
}

fn opened_as(by: Option<&str>, page_seen: Option<&str>, last_seen: Option<&str>) -> Opened {
    Opened {
        by: by.map(str::to_string),
        page_seen: page_seen.map(str::to_string),
        last_seen: last_seen.map(str::to_string),
        schema: Some(1),
    }
}

/// Which version had the data last, from what the database says.
#[test]
fn another_version_had_the_data_when_the_record_or_the_page_says_so() {
    // No record of who opened it: a version from before the record was
    // kept, named where its page wrote its own version.
    assert_eq!(
        left_by_another(&opened_as(None, None, Some(BEFORE)), RUNNING),
        Some(Some(BEFORE.to_string()))
    );
    assert_eq!(
        left_by_another(&opened_as(None, None, None), RUNNING),
        Some(None)
    );
    // The marker a schema step writes for an upgraded install is no version.
    assert_eq!(
        left_by_another(&opened_as(None, None, Some("0")), RUNNING),
        Some(None)
    );
    // Even a database that names this version as the last seen, with no
    // record: this version writes one, so it was not this version.
    assert_eq!(
        left_by_another(&opened_as(None, None, Some(RUNNING)), RUNNING),
        Some(None)
    );
    // Another version's record.
    assert_eq!(
        left_by_another(&opened_as(Some(BEFORE), None, None), RUNNING),
        Some(Some(BEFORE.to_string()))
    );
    // That version's page had named it, and another is named now: a
    // version that keeps no record ran after the one that did.
    assert_eq!(
        left_by_another(
            &opened_as(Some("9.0.0"), Some("9.0.0"), Some(BEFORE)),
            RUNNING
        ),
        Some(Some(BEFORE.to_string()))
    );
    // Its page never named it: the name there is from before it.
    assert_eq!(
        left_by_another(&opened_as(Some("9.0.0"), None, Some(BEFORE)), RUNNING),
        Some(Some("9.0.0".to_string()))
    );
    // This version's own record, and nothing since.
    assert_eq!(
        left_by_another(
            &opened_as(Some(RUNNING), Some(RUNNING), Some(RUNNING)),
            RUNNING
        ),
        None
    );
    // This version opened it and its page has not loaded yet: the version
    // named is still the one the copy was taken for, not a later visitor.
    assert_eq!(
        left_by_another(&opened_as(Some(RUNNING), None, Some(BEFORE)), RUNNING),
        None
    );
    // Its page had named this version, and another is named now: that one
    // has had the data since.
    assert_eq!(
        left_by_another(
            &opened_as(Some(RUNNING), Some(RUNNING), Some(BEFORE)),
            RUNNING
        ),
        Some(Some(BEFORE.to_string()))
    );
    // This version handed the data to another (its record names that one)
    // and that one's page never named itself: the hand-over never
    // happened, and the data is still this version's.
    assert_eq!(
        left_by_another(
            &opened_as(Some(BEFORE), Some(RUNNING), Some(RUNNING)),
            RUNNING
        ),
        None
    );
    // Its page did: it has had the data since.
    assert_eq!(
        left_by_another(
            &opened_as(Some(BEFORE), Some(RUNNING), Some(BEFORE)),
            RUNNING
        ),
        Some(Some(BEFORE.to_string()))
    );
    // A third version sees another's record whatever the page says.
    assert_eq!(
        left_by_another(
            &opened_as(Some(BEFORE), Some(RUNNING), Some(RUNNING)),
            "9.3.0"
        ),
        Some(Some(BEFORE.to_string()))
    );
    // A file that holds no schema was never this application's data.
    let empty = Opened {
        schema: None,
        ..opened_as(None, None, Some(BEFORE))
    };
    assert_eq!(left_by_another(&empty, RUNNING), None);
}

/// The copy is the database as the version before left it: whole, one
/// file, its schema not yet stepped, and recorded.
#[test]
fn a_copy_is_kept_before_another_version_s_data_is_first_opened() {
    let (tmp, path) = left_by_the_version_before();
    let (before, conn) = start(&tmp, &path, RUNNING, 5_000);
    assert!(before.another);
    let copy = kept_copy(&before);
    assert_eq!(copy.opened_by, RUNNING);
    assert_eq!(copy.left_by.as_deref(), Some(BEFORE));
    assert_eq!(copy.at_ms, 5_000);
    assert_eq!(copy.schema, db::SCHEMA_VERSION - 1);

    let file = folder(tmp.path()).join(&copy.file);
    assert_eq!(copy.bytes, std::fs::metadata(&file).unwrap().len());
    assert!(copy.bytes > 0);
    // One file: a database that keeps no log beside itself.
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(&bytes[..16], b"SQLite format 3\0");
    assert_eq!((bytes[18], bytes[19]), (1, 1), "not a write-ahead log");
    let beside: Vec<String> = std::fs::read_dir(folder(tmp.path()))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let mut expected = vec![copy.file.clone(), RECORD.to_string()];
    expected.sort();
    let mut found = beside.clone();
    found.sort();
    assert_eq!(found, expected, "nothing half-written is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "readable by this account alone");
    }

    // What it holds is what the version before left.
    let kept = read_only(&file);
    assert_eq!(integrity(&kept), "ok");
    assert_eq!(schema_of(&kept), Some(db::SCHEMA_VERSION - 1));
    assert_eq!(projects(&kept), ["p-old"]);
    assert_eq!(kinds(&kept), ["first", "second"]);
    assert!(ledger::verify(&kept, ledger::APP_CHAIN).unwrap().ok());
    assert_eq!(setting(&kept, OPENED_BY), None);

    // The database itself went on to this version's schema, and says who
    // has it.
    assert_eq!(schema_of(&conn), Some(db::SCHEMA_VERSION));
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(RUNNING));
    assert_eq!(setting(&conn, PAGE_SEEN), None);

    // The record says the same as the outcome.
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(folder(tmp.path()).join(RECORD)).unwrap())
            .unwrap();
    assert_eq!(record["copy"]["file"], copy.file.as_str());
    assert_eq!(record["copy"]["openedBy"], RUNNING);
    assert_eq!(record["copy"]["leftBy"], BEFORE);
    assert_eq!(record["copy"]["atMs"], 5_000);
    assert_eq!(record["copy"]["bytes"], copy.bytes);
    assert_eq!(record["copy"]["schema"], db::SCHEMA_VERSION - 1);
    assert!(record["missed"].is_null());
}

/// The same version starting again keeps no second copy and leaves the
/// first alone; nor does a start before its page has loaded.
#[test]
fn no_copy_is_made_when_this_version_had_the_data_last() {
    let (tmp, path) = left_by_the_version_before();
    let (before, conn) = start(&tmp, &path, RUNNING, 5_000);
    let copy = kept_copy(&before);
    drop(conn);

    // The first start ended before the page loaded: the version before is
    // still the one named as last seen.
    let (again, conn) = start(&tmp, &path, RUNNING, 6_000);
    assert_eq!(
        again,
        Before {
            another: false,
            outcome: Outcome::Nothing
        }
    );
    // Now the page loads and names this version.
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(RUNNING)).unwrap();
    page_named(&conn, Some(RUNNING), RUNNING);
    assert_eq!(setting(&conn, PAGE_SEEN).as_deref(), Some(RUNNING));
    drop(conn);

    let (third, conn) = start(&tmp, &path, RUNNING, 7_000);
    assert_eq!(third.outcome, Outcome::Nothing);
    drop(conn);
    let kept = status(tmp.path(), RUNNING).copy.expect("the first copy");
    assert_eq!(kept.copy, copy);
    assert!(kept.restorable);
}

/// The version before is put back by hand and run, and this version is
/// installed again: its page named itself, so the data it had since is
/// what the new copy holds.
#[test]
fn a_version_that_ran_in_between_is_seen_by_the_version_its_page_named() {
    let (tmp, path) = left_by_the_version_before();
    let (before, conn) = start(&tmp, &path, RUNNING, 5_000);
    let first = kept_copy(&before);
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(RUNNING)).unwrap();
    page_named(&conn, Some(RUNNING), RUNNING);
    // The version before runs on the data: it adds a project, and its page
    // names itself. It keeps no record of having opened it.
    add_project(&conn, "p-between");
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(BEFORE)).unwrap();
    page_named(&conn, Some(BEFORE), RUNNING);
    drop(conn);

    let (again, conn) = start(&tmp, &path, RUNNING, 8_000);
    let second = kept_copy(&again);
    assert_ne!(second.file, first.file);
    assert_eq!(second.left_by.as_deref(), Some(BEFORE));
    assert!(!folder(tmp.path()).join(&first.file).exists());
    let kept = read_only(&folder(tmp.path()).join(&second.file));
    assert_eq!(projects(&kept), ["p-between", "p-old"]);
    // The note is taken again only once this version's page names it.
    assert_eq!(setting(&conn, PAGE_SEEN), None);
}

/// Nothing is made where there is nothing to keep.
#[test]
fn a_first_install_keeps_no_copy_and_makes_no_folder() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join(db::DB_FILE);
    let before = before_opening(tmp.path(), &path, RUNNING, 1);
    assert_eq!(
        before,
        Before {
            another: false,
            outcome: Outcome::Nothing
        }
    );
    assert!(!path.exists(), "asking makes no database");
    assert!(!folder(tmp.path()).exists());
    let conn = db::open(&path).unwrap();
    opened(&conn, RUNNING, before.another).unwrap();
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(RUNNING));
    drop(conn);
    // Its second start is this version's own data.
    assert_eq!(
        before_opening(tmp.path(), &path, RUNNING, 2).outcome,
        Outcome::Nothing
    );
    let kept = status(tmp.path(), RUNNING);
    assert!(kept.copy.is_none() && kept.missed.is_none() && kept.set_aside.is_empty());
}

/// A copy that cannot be made stops nothing: the application starts on its
/// data, the record says there is no copy from then and why, and the copy
/// from before stays until a new one is whole.
#[test]
fn a_start_goes_on_when_the_copy_fails_and_the_old_copy_stays_until_a_new_one_is_whole() {
    let (tmp, path) = left_by_the_version_before();
    let (before, conn) = start(&tmp, &path, RUNNING, 5_000);
    let first = kept_copy(&before);
    add_project(&conn, "p-later");
    drop(conn);

    // The next version's copy cannot be written: a folder stands where the
    // file it is written to would be.
    let next = "9.3.0";
    let dir = folder(tmp.path());
    let in_the_way = dir.join(format!("data-before-{next}-6000.db.partial"));
    std::fs::create_dir(&in_the_way).unwrap();
    let failed = before_opening(tmp.path(), &path, next, 6_000);
    assert!(failed.another);
    let Outcome::Missed(why) = &failed.outcome else {
        panic!("the copy could not be written: {failed:?}")
    };
    assert!(!why.is_empty());
    // The start goes on: the data is opened and stepped as ever.
    let conn = db::open(&path).unwrap();
    opened(&conn, next, failed.another).unwrap();
    assert_eq!(schema_of(&conn), Some(db::SCHEMA_VERSION));
    assert_eq!(projects(&conn), ["p-later", "p-old"]);
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(next));
    drop(conn);
    // The record: no copy from then, why, and the earlier copy still there.
    let kept = status(tmp.path(), next);
    let missed = kept.missed.expect("the record says there is no copy");
    assert_eq!(missed.opened_by, next);
    assert_eq!(missed.at_ms, 6_000);
    assert_eq!(&missed.why, why);
    let still = kept.copy.expect("the copy from before stays");
    assert_eq!(still.copy, first);
    assert!(!still.restorable, "it is not this version's copy");
    assert!(dir.join(&first.file).is_file());
    let refused = {
        let mut conn = db::open(&path).unwrap();
        unchanged(restore(&mut conn, tmp.path(), next, RUNNING, 6_500).unwrap_err())
    };
    assert!(
        refused.contains("before version 9.2.0 first opened the data, not this version"),
        "{refused}"
    );
    assert!(status(tmp.path(), next).set_aside.is_empty());

    // A later version's copy is whole: only then does the old one go.
    std::fs::remove_dir(&in_the_way).unwrap();
    let later = "9.4.0";
    let done = before_opening(tmp.path(), &path, later, 7_000);
    let second = kept_copy(&done);
    assert_eq!(second.left_by.as_deref(), Some(next));
    assert!(!dir.join(&first.file).exists());
    let kept = status(tmp.path(), later);
    assert_eq!(kept.copy.expect("the new copy").copy, second);
    assert!(kept.missed.is_none(), "the failure is no longer the news");
    assert_eq!(
        projects(&read_only(&dir.join(&second.file))),
        ["p-later", "p-old"]
    );
}

/// Room is asked for before the copy is written; where the system does
/// not say how much is free, the copy is tried.
#[test]
fn a_copy_is_not_begun_without_room_for_it() {
    let said = enough(10 * 1024 * 1024, Some(1024 * 1024)).unwrap_err();
    assert!(
        said.starts_with(
            "there is not enough room on the disk: it needs 26.0 MB and 1.0 MB is free"
        ),
        "{said}"
    );
    assert_eq!(enough(100, Some(100 + MARGIN)), Ok(()));
    assert!(enough(100, Some(100 + MARGIN - 1)).is_err());
    assert_eq!(enough(100, None), Ok(()));
    assert_eq!(enough(u64::MAX, None), Ok(()));
    assert!(enough(u64::MAX, Some(u64::MAX - 1)).is_err());
    // This system says how much is free in a folder that exists.
    #[cfg(any(unix, windows))]
    {
        let tmp = TempDir::new().unwrap();
        assert!(free_bytes(tmp.path()).is_some_and(|free| free > 0));
    }
}

/// The kept copy is listed with its date and size, and deleted when asked.
#[test]
fn the_kept_copy_is_listed_and_deleted() {
    let (tmp, path) = left_by_the_version_before();
    let (before, conn) = start(&tmp, &path, RUNNING, 5_000);
    drop(conn);
    let copy = kept_copy(&before);
    let dir = folder(tmp.path());
    let kept = status(tmp.path(), RUNNING);
    assert_eq!(kept.folder, dir.to_string_lossy());
    let view = kept.copy.expect("listed");
    assert_eq!(view.copy, copy);
    assert_eq!(view.path, dir.join(&copy.file).to_string_lossy());
    assert!(view.restorable);
    assert_eq!(kept.set_aside_as, "data-set-aside-from-9.2.0.db");
    // As the page reads it.
    let json = serde_json::to_value(status(tmp.path(), RUNNING)).unwrap();
    assert_eq!(json["copy"]["atMs"], 5_000);
    assert_eq!(json["copy"]["bytes"], copy.bytes);
    assert_eq!(json["copy"]["restorable"], true);
    assert_eq!(json["setAside"], serde_json::json!([]));

    delete_copy(tmp.path()).unwrap();
    assert!(!dir.join(&copy.file).exists());
    let kept = status(tmp.path(), RUNNING);
    assert!(kept.copy.is_none());
    // Deleting what is not there is not an error.
    delete_copy(tmp.path()).unwrap();
    // The database itself was never touched.
    assert_eq!(projects(&db::open(&path).unwrap()), ["p-old"]);
}

/// A record that names a file of another name, or a path, is not acted on.
#[test]
fn only_files_of_its_own_names_are_listed_or_deleted() {
    assert!(is_ours("data-before-9.2.0-5000.db", COPY_PREFIX));
    assert!(is_ours("data-set-aside-from-9.2.0-2.db", SET_ASIDE_PREFIX));
    for other in [
        "corelens.db",
        "kept.json",
        "data-before-.db/../../corelens.db",
        "data-before-9.2.0-5000.db.partial",
        "data-before-..db",
        "data-before-.db",
        "../data-before-9.2.0-5000.db",
        "data-before-9.2.0 5000.db",
    ] {
        assert!(!is_ours(other, COPY_PREFIX), "{other}");
    }
    assert_eq!(plain("9.2.0"), "9.2.0");
    assert_eq!(plain("../../9.2.0"), "....9.2.0");
    assert_eq!(plain("9.2.0-rc.1"), "9.2.0-rc.1");
    assert_eq!(plain("/\\"), "unknown");

    let (tmp, path) = left_by_the_version_before();
    let (_, conn) = start(&tmp, &path, RUNNING, 5_000);
    drop(conn);
    let dir = folder(tmp.path());
    // A record changed to name the database itself deletes nothing.
    std::fs::write(
        dir.join(RECORD),
        r#"{"copy":{"file":"../corelens.db","openedBy":"9.2.0","leftBy":null,"atMs":1,"bytes":1,"schema":1},"missed":null}"#,
    )
    .unwrap();
    assert!(status(tmp.path(), RUNNING).copy.is_none());
    delete_copy(tmp.path()).unwrap();
    assert!(path.is_file(), "the database is still there");
    for name in [
        "../corelens.db",
        "kept.json",
        "",
        "data-set-aside-from-x.db",
    ] {
        let refused = delete_set_aside(tmp.path(), name).unwrap_err();
        assert!(refused.contains("is not data set aside here"), "{refused}");
    }
    assert!(path.is_file() && dir.join(RECORD).is_file());
}

/// The work done since this version first opened the data: a project, a
/// ledger record, and a trial marker that has seen a later time.
pub(crate) fn work_since(conn: &Connection) {
    add_project(conn, "p-new");
    note(conn, "third");
    marker::DbPlace(conn)
        .write(&marker::seal(
            "database",
            INSTALL,
            Marker {
                first: 1_000,
                latest: 5_000,
            },
        ))
        .unwrap();
}

/// A restore sets the data aside whole, puts the copy in its place on the
/// connection in use, records itself in the ledger of the data it
/// produced, and never moves the trial's marker back.
#[test]
fn a_restore_sets_the_data_aside_and_puts_the_copy_in_its_place() {
    let (tmp, path) = left_by_the_version_before();
    let (before, mut conn) = start(&tmp, &path, RUNNING, 5_000);
    let copy = kept_copy(&before);
    work_since(&conn);
    assert_eq!(kinds(&conn), ["first", "second", "third"]);

    let restored = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap();
    let dir = folder(tmp.path());
    assert_eq!(
        restored,
        Restored {
            set_aside: dir.join("data-set-aside-from-9.2.0.db"),
            copy_at_ms: 5_000,
        }
    );

    // Set aside: the data as it was, whole, at this version's schema.
    let aside = read_only(&restored.set_aside);
    assert_eq!(integrity(&aside), "ok");
    assert_eq!(schema_of(&aside), Some(db::SCHEMA_VERSION));
    assert_eq!(projects(&aside), ["p-new", "p-old"]);
    assert_eq!(kinds(&aside), ["first", "second", "third"]);
    assert!(ledger::verify(&aside, ledger::APP_CHAIN).unwrap().ok());
    assert_eq!(
        held_marker(&aside).unwrap().1,
        Marker {
            first: 1_000,
            latest: 5_000
        }
    );
    drop(aside);
    let bytes = std::fs::read(&restored.set_aside).unwrap();
    assert_eq!((bytes[18], bytes[19]), (1, 1), "one file, no log beside it");
    assert!(!dir.join("data-set-aside-from-9.2.0.db-wal").exists());
    assert!(!dir.join("data-set-aside-from-9.2.0.db.partial").exists());

    // In its place: the copy, whole, at the schema the version before left.
    assert_eq!(integrity(&conn), "ok");
    assert_eq!(schema_of(&conn), Some(db::SCHEMA_VERSION - 1));
    assert_eq!(projects(&conn), ["p-old"]);
    assert_eq!(setting(&conn, OPENED_BY), None);
    assert_eq!(
        setting(&conn, db::LAST_SEEN_VERSION_KEY).as_deref(),
        Some(BEFORE)
    );

    // Its ledger verifies, and its last record says what happened.
    let verified = ledger::verify(&conn, ledger::APP_CHAIN).unwrap();
    assert!(verified.ok(), "{verified:?}");
    assert_eq!(kinds(&conn), ["first", "second", RESTORED_KIND]);
    let records = ledger::records(&conn, ledger::APP_CHAIN).unwrap();
    let (seq, _, actor, body) = &records[2];
    assert_eq!((*seq, actor.as_str()), (3, ledger::ENGINEER));
    assert_eq!(body["copyTakenAtMs"], 5_000);
    assert_eq!(body["copyTakenBeforeVersion"], RUNNING);
    assert_eq!(body["copyLeftByVersion"], BEFORE);
    assert_eq!(body["copySchema"], db::SCHEMA_VERSION - 1);
    assert_eq!(body["restoredByVersion"], RUNNING);
    assert_eq!(body["goingBackToVersion"], BEFORE);
    assert_eq!(body["setAsideFile"], "data-set-aside-from-9.2.0.db");
    assert_eq!(body["setAsideFolder"], "before-update, in the data folder");
    // What of the ledger is now only in the data set aside: the one record
    // made since the copy, and where its chain stood.
    assert_eq!(body["setAsideRecords"], 1);
    let chains = body["setAsideChains"].as_array().expect("the chains");
    assert_eq!(chains.len(), 1, "{chains:?}");
    assert_eq!(chains[0]["chain"], ledger::APP_CHAIN);
    assert_eq!(chains[0]["head"]["seq"], 3);
    assert_eq!(chains[0]["endsAtHere"], 2);
    let head_set_aside: String = read_only(&restored.set_aside)
        .query_row(
            "SELECT hash FROM ledger WHERE chain = ?1 AND seq = 3",
            params![ledger::APP_CHAIN],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(chains[0]["head"]["hash"], head_set_aside.as_str());
    // The going-back is on record as a restore under way, naming the file.
    let under_way = going(tmp.path()).expect("on record");
    assert_eq!(
        (
            under_way.from.as_str(),
            under_way.to.as_str(),
            under_way.stage
        ),
        (RUNNING, BEFORE, Stage::Restoring)
    );
    assert_eq!(
        under_way.set_aside.as_deref(),
        Some("data-set-aside-from-9.2.0.db")
    );
    assert!(body["what"].as_str().unwrap().contains("set aside"));
    assert!(body["osAccount"].is_string());
    let at_ms: i64 = conn
        .query_row(
            "SELECT at_ms FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
            params![ledger::APP_CHAIN],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(at_ms, 9_000);

    // The trial's marker: the first start as it was, the latest time seen
    // the later of the two, never the copy's earlier one.
    let (install, held) = held_marker(&conn).expect("a marker that opens");
    assert_eq!(install, INSTALL);
    assert_eq!(
        held,
        Marker {
            first: 1_000,
            latest: 5_000
        }
    );

    // The file on disk is that data: another connection reads the same.
    let other = Connection::open(&path).unwrap();
    assert_eq!(schema_of(&other), Some(db::SCHEMA_VERSION - 1));
    assert_eq!(projects(&other), ["p-old"]);
    assert_eq!(kinds(&other), ["first", "second", RESTORED_KIND]);
    drop(other);

    // The copy is still kept, and the data set aside is listed.
    let kept = status(tmp.path(), RUNNING);
    assert_eq!(kept.copy.expect("still kept").copy, copy);
    assert_eq!(kept.set_aside.len(), 1);
    assert_eq!(kept.set_aside[0].file, "data-set-aside-from-9.2.0.db");
    assert_eq!(kept.set_aside[0].path, restored.set_aside.to_string_lossy());
    assert_eq!(kept.set_aside[0].bytes, bytes.len() as u64);
    // The next one would not take its name.
    assert_eq!(kept.set_aside_as, "data-set-aside-from-9.2.0-2.db");

    // The version before opens what is there: its schema is the one it
    // left, so this version's opening it again steps it as any update.
    drop(conn);
    let again = db::open(&path).unwrap();
    assert_eq!(schema_of(&again), Some(db::SCHEMA_VERSION));
    assert_eq!(projects(&again), ["p-old"]);
    assert!(ledger::verify(&again, ledger::APP_CHAIN).unwrap().ok());
}

/// When the installer does not take over, the data set aside is the
/// database again, exactly, and its file is gone.
#[test]
fn data_set_aside_is_put_back_as_it_was() {
    let (tmp, path) = left_by_the_version_before();
    let (_, mut conn) = start(&tmp, &path, RUNNING, 5_000);
    work_since(&conn);
    let restored = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap();
    assert_eq!(projects(&conn), ["p-old"]);

    put_back(&mut conn, &restored.set_aside).unwrap();
    assert_eq!(integrity(&conn), "ok");
    assert_eq!(schema_of(&conn), Some(db::SCHEMA_VERSION));
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    // No trace of the restore: the ledger is the one that was set aside.
    assert_eq!(kinds(&conn), ["first", "second", "third"]);
    assert!(ledger::verify(&conn, ledger::APP_CHAIN).unwrap().ok());
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(RUNNING));
    assert_eq!(held_marker(&conn).unwrap().1.latest, 5_000);
    assert!(!restored.set_aside.exists());
    let kept = status(tmp.path(), RUNNING);
    assert!(kept.set_aside.is_empty());
    assert!(kept.copy.is_some(), "the copy from before is still kept");
    // And it is still usable: written to, and read by another connection.
    add_project(&conn, "p-after");
    assert_eq!(
        projects(&Connection::open(&path).unwrap()),
        ["p-after", "p-new", "p-old"]
    );
}

/// A restore that cannot be finished changes nothing: the data is as it
/// was, and no file is left set aside.
#[test]
fn a_restore_that_cannot_be_recorded_is_undone() {
    let (tmp, path) = left_by_the_version_before();
    let (before, mut conn) = start(&tmp, &path, RUNNING, 5_000);
    let copy = kept_copy(&before);
    work_since(&conn);
    // The copy cannot take a ledger record: the table its text goes in is
    // gone from it.
    Connection::open(folder(tmp.path()).join(&copy.file))
        .unwrap()
        .execute_batch("DROP TABLE ledger_body;")
        .unwrap();

    let refused = unchanged(restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap_err());
    assert!(
        refused.starts_with(
            "The copy could not be put back: the restore could not be put on record in the ledger"
        ),
        "{refused}"
    );
    assert!(
        refused.ends_with("Nothing was changed: the data is as it was."),
        "{refused}"
    );
    assert_eq!(integrity(&conn), "ok");
    assert_eq!(schema_of(&conn), Some(db::SCHEMA_VERSION));
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert_eq!(kinds(&conn), ["first", "second", "third"]);
    assert!(status(tmp.path(), RUNNING).set_aside.is_empty());
    assert_eq!(
        projects(&Connection::open(&path).unwrap()),
        ["p-new", "p-old"]
    );
    assert_eq!(going(tmp.path()), None, "no going-back is left on record");
}

/// A copy that is not whole is found before anything is changed.
#[test]
fn a_copy_that_is_not_whole_is_never_put_back() {
    let (tmp, path) = left_by_the_version_before();
    let (before, mut conn) = start(&tmp, &path, RUNNING, 5_000);
    let copy = kept_copy(&before);
    work_since(&conn);
    let file = folder(tmp.path()).join(&copy.file);
    // The schema it says it holds is not the one recorded for it.
    Connection::open(&file)
        .unwrap()
        .execute_batch("UPDATE schema_info SET version = 7;")
        .unwrap();
    let refused = unchanged(restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap_err());
    assert!(
        refused.starts_with("The copy is not whole: it holds schema 7, not"),
        "{refused}"
    );
    // Cut short: not a database any more.
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(&file, &bytes[..bytes.len() / 2]).unwrap();
    let refused = unchanged(restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap_err());
    assert!(
        refused.starts_with("The copy is not whole:")
            || refused.starts_with("The copy could not be opened:"),
        "{refused}"
    );
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert!(status(tmp.path(), RUNNING).set_aside.is_empty());
    // And with no copy at all.
    delete_copy(tmp.path()).unwrap();
    let refused = unchanged(restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap_err());
    assert_eq!(
        refused,
        "There is no copy of the data from before this version to put back."
    );
}

/// Data set aside is listed until the person deletes it, and a second
/// restore never writes over the first one's file.
#[test]
fn data_set_aside_is_kept_until_it_is_deleted() {
    let (tmp, path) = left_by_the_version_before();
    let (_, mut conn) = start(&tmp, &path, RUNNING, 5_000);
    work_since(&conn);
    let first = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap();
    // The installer does not take over and is asked again later, without
    // the first file having been put back.
    let second = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_500).unwrap();
    assert_ne!(first.set_aside, second.set_aside);
    assert!(second.set_aside.ends_with("data-set-aside-from-9.2.0-2.db"));
    let listed: Vec<String> = status(tmp.path(), RUNNING)
        .set_aside
        .into_iter()
        .map(|s| s.file)
        .collect();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&"data-set-aside-from-9.2.0.db".to_string()));
    // The first still holds the work.
    assert_eq!(projects(&read_only(&first.set_aside)), ["p-new", "p-old"]);

    delete_set_aside(tmp.path(), "data-set-aside-from-9.2.0.db").unwrap();
    assert!(!first.set_aside.exists());
    assert!(second.set_aside.is_file());
    let listed = status(tmp.path(), RUNNING).set_aside;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file, "data-set-aside-from-9.2.0-2.db");
    // Deleting it twice says it is not there.
    assert!(delete_set_aside(tmp.path(), "data-set-aside-from-9.2.0.db").is_err());
    drop(conn);
    assert!(path.is_file());
}

/// Going back with the data kept says the earlier version has it, so the
/// next newer version to open it keeps a copy first, of the data as the
/// earlier version left it.
#[test]
fn data_handed_to_an_earlier_version_is_copied_again_by_the_next_newer_one() {
    let (tmp, path) = left_by_the_version_before();
    let (before, conn) = start(&tmp, &path, RUNNING, 5_000);
    let first = kept_copy(&before);
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(RUNNING)).unwrap();
    page_named(&conn, Some(RUNNING), RUNNING);
    work_since(&conn);
    handed_to(&conn, BEFORE).unwrap();
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(BEFORE));
    // The earlier version runs: its page names itself, and it works.
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(BEFORE)).unwrap();
    add_project(&conn, "p-in-earlier");
    drop(conn);

    let (again, conn) = start(&tmp, &path, RUNNING, 8_000);
    let second = kept_copy(&again);
    assert_ne!(second.file, first.file);
    assert_eq!(second.left_by.as_deref(), Some(BEFORE));
    assert_eq!(
        projects(&read_only(&folder(tmp.path()).join(&second.file))),
        ["p-in-earlier", "p-new", "p-old"]
    );
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(RUNNING));
}

/// The data was handed to the earlier version and the installer never
/// finished: this version starts again on its own data. The copy from
/// before the update is not replaced by a copy of today's data.
#[test]
fn a_hand_over_that_never_happened_leaves_the_kept_copy_as_it_is() {
    let (tmp, path, conn) = in_use_since_an_update();
    let first = status(tmp.path(), RUNNING).copy.expect("the copy").copy;
    handed_to(&conn, BEFORE).unwrap();
    drop(conn);

    let (again, conn) = start(&tmp, &path, RUNNING, 8_000);
    assert_eq!(
        again,
        Before {
            another: false,
            outcome: Outcome::Nothing
        }
    );
    let kept = status(tmp.path(), RUNNING).copy.expect("still kept");
    assert_eq!(kept.copy, first);
    assert!(kept.restorable);
    assert_eq!(
        projects(&read_only(&folder(tmp.path()).join(&first.file))),
        ["p-old"],
        "the copy is still the data from before the update"
    );
    // The data says this version has it again.
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(RUNNING));
    assert_eq!(setting(&conn, PAGE_SEEN).as_deref(), Some(RUNNING));
}

/// This version on the data the version before left: the copy kept at
/// its first start, its page having named it, and work done since.
fn in_use_since_an_update() -> (TempDir, PathBuf, Connection) {
    let (tmp, path) = left_by_the_version_before();
    let (before, conn) = start(&tmp, &path, RUNNING, 5_000);
    kept_copy(&before);
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(RUNNING)).unwrap();
    page_named(&conn, Some(RUNNING), RUNNING);
    work_since(&conn);
    (tmp, path, conn)
}

/// A going-back with the copy put back, as far as the installer being
/// started: the data set aside, the copy in place, the record written, and
/// the process gone without closing anything. Gives the file set aside.
fn gone_as_the_installer_started() -> (TempDir, PathBuf, PathBuf) {
    let (tmp, path, mut conn) = in_use_since_an_update();
    let restored = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap();
    going_handed(
        tmp.path(),
        &conn,
        RUNNING,
        BEFORE,
        Some(&restored.set_aside),
        9_000,
    )
    .unwrap();
    // The process ends as the installer starts: nothing is closed.
    std::mem::forget(conn);
    (tmp, path, restored.set_aside)
}

fn note_of(what: What, file: Option<&str>) -> Note {
    Note {
        at_ms: 10_000,
        what,
        from: Some(RUNNING.into()),
        to: Some(BEFORE.into()),
        file: file.map(str::to_string),
        set_aside: None,
        why: None,
    }
}

/// The installer was started with the copy put back and never finished:
/// the next start of this version finds the data untouched since, puts
/// the data set aside back before anything opens it, and says so.
#[test]
fn a_restore_whose_installer_never_finished_is_undone_at_the_next_start() {
    let (tmp, path, aside) = gone_as_the_installer_started();
    let handed = going(tmp.path()).expect("on record");
    assert_eq!(handed.stage, Stage::Handed);
    assert_eq!(handed.digest.as_ref().map(String::len), Some(64));
    // What another program reads now is the earlier data.
    assert_eq!(projects(&Connection::open(&path).unwrap()), ["p-old"]);
    let first = status(tmp.path(), RUNNING).copy.expect("the copy").copy;

    let note = at_start(tmp.path(), &path, RUNNING, 10_000).expect("it is said");
    assert_eq!(
        note,
        note_of(What::DataPutBack, Some("data-set-aside-from-9.2.0.db"))
    );
    assert!(!aside.exists(), "the file is the data again");
    assert_eq!(going(tmp.path()), None);

    // The start goes on as any start of this version on its own data: no
    // new copy, and the copy from before the update is still the one kept.
    let (before, conn) = start(&tmp, &path, RUNNING, 10_000);
    assert_eq!(before.outcome, Outcome::Nothing);
    assert_eq!(integrity(&conn), "ok");
    assert_eq!(schema_of(&conn), Some(db::SCHEMA_VERSION));
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert_eq!(kinds(&conn), ["first", "second", "third"]);
    let kept = status(tmp.path(), RUNNING);
    assert_eq!(kept.copy.expect("still kept").copy, first);
    assert!(kept.set_aside.is_empty());
    assert_eq!(kept.note, Some(note.clone()), "kept until it is read");

    // It is on record in the ledger of the data that is back.
    on_record(&conn, &note, RUNNING);
    assert_eq!(kinds(&conn), ["first", "second", "third", UNFINISHED_KIND]);
    assert!(ledger::verify(&conn, ledger::APP_CHAIN).unwrap().ok());
    let records = ledger::records(&conn, ledger::APP_CHAIN).unwrap();
    let (_, _, actor, body) = &records[3];
    assert_eq!(actor, ledger::CORELENS);
    assert_eq!(body["fromVersion"], RUNNING);
    assert_eq!(body["toVersion"], BEFORE);
    assert_eq!(body["file"], "data-set-aside-from-9.2.0.db");
    assert!(body["what"].as_str().unwrap().contains("did not finish"));

    // Read: it is not said again, and a later start says nothing.
    note_read(tmp.path()).unwrap();
    assert_eq!(status(tmp.path(), RUNNING).note, None);
    drop(conn);
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 11_000), None);
}

/// The installer finished and the earlier version worked on the data it
/// was given: a later start of this version finds the files changed and
/// leaves them, and the data set aside, exactly as they are.
#[test]
fn data_the_earlier_version_worked_on_is_never_written_over() {
    let (tmp, path, aside) = gone_as_the_installer_started();
    {
        // The earlier version, which keeps no record of its own.
        let earlier = Connection::open(&path).unwrap();
        add_project(&earlier, "p-in-earlier");
    }
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 10_000), None);
    assert_eq!(
        projects(&Connection::open(&path).unwrap()),
        ["p-in-earlier", "p-old"]
    );
    assert!(aside.is_file(), "the data set aside stays in its file");
    assert_eq!(projects(&read_only(&aside)), ["p-new", "p-old"]);
    assert_eq!(going(tmp.path()), None, "seen to once, and not again");
    assert_eq!(status(tmp.path(), RUNNING).note, None);
}

/// The version that was gone back to starts: that is the going-back
/// having happened, and nothing is put back.
#[test]
fn the_version_gone_back_to_finds_the_data_it_was_given() {
    let (tmp, path, aside) = gone_as_the_installer_started();
    assert_eq!(at_start(tmp.path(), &path, BEFORE, 10_000), None);
    assert_eq!(projects(&Connection::open(&path).unwrap()), ["p-old"]);
    assert!(aside.is_file());
    assert_eq!(going(tmp.path()), None);
}

/// A third version, installed by other means after a going-back that did
/// not finish, undoes nothing: it opens the data it finds, and the data
/// set aside stays in its file, listed, for the person to put back.
#[test]
fn only_the_version_that_was_going_back_undoes_its_going_back() {
    for other in ["9.0.0", "9.3.0"] {
        let (tmp, path, aside) = gone_as_the_installer_started();
        assert_eq!(at_start(tmp.path(), &path, other, 10_000), None, "{other}");
        assert_eq!(projects(&Connection::open(&path).unwrap()), ["p-old"]);
        assert!(aside.is_file());
        assert_eq!(projects(&read_only(&aside)), ["p-new", "p-old"]);
        assert_eq!(going(tmp.path()), None, "seen to once, and not again");
        let kept = status(tmp.path(), other);
        assert_eq!(kept.set_aside.len(), 1, "still listed");
        assert_eq!(kept.note, None);
    }
    // The same where no installer was ever started.
    let (tmp, path, mut conn) = in_use_since_an_update();
    let restored = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap();
    std::mem::forget(conn);
    assert_eq!(at_start(tmp.path(), &path, "9.3.0", 10_000), None);
    assert!(restored.set_aside.is_file());
    assert_eq!(projects(&Connection::open(&path).unwrap()), ["p-old"]);
}

/// The process died while the copy was being put in place, before any
/// installer was started: the next start puts the data set aside back,
/// whichever of the two the database holds.
#[test]
fn a_restore_cut_short_is_undone_at_the_next_start() {
    let (tmp, path, mut conn) = in_use_since_an_update();
    let restored = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap();
    std::mem::forget(conn);
    assert_eq!(going(tmp.path()).unwrap().stage, Stage::Restoring);
    let note = at_start(tmp.path(), &path, RUNNING, 10_000).expect("it is said");
    assert_eq!(note.what, What::DataPutBack);
    assert!(!restored.set_aside.exists());
    let conn = db::open(&path).unwrap();
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert_eq!(kinds(&conn), ["first", "second", "third"]);
    assert_eq!(going(tmp.path()), None);
}

/// It died sooner still, while the data was being set aside: the database
/// was never touched, and what was half written is removed.
#[test]
fn a_restore_cut_short_before_the_data_was_set_aside_changes_nothing() {
    let (tmp, path, conn) = in_use_since_an_update();
    drop(conn);
    let dir = folder(tmp.path());
    write_going(
        &dir,
        &Going {
            from: RUNNING.into(),
            to: BEFORE.into(),
            stage: Stage::Restoring,
            set_aside: Some("data-set-aside-from-9.2.0.db".into()),
            digest: None,
            at_ms: 9_000,
        },
    )
    .unwrap();
    let half = dir.join("data-set-aside-from-9.2.0.db.partial");
    std::fs::write(&half, b"half a database").unwrap();
    std::fs::write(dir.join("data-set-aside-from-9.2.0.db.partial-wal"), b"x").unwrap();

    assert_eq!(at_start(tmp.path(), &path, RUNNING, 10_000), None);
    assert!(!half.exists(), "what was half written is gone");
    assert!(!dir
        .join("data-set-aside-from-9.2.0.db.partial-wal")
        .exists());
    assert_eq!(going(tmp.path()), None);
    assert_eq!(projects(&db::open(&path).unwrap()), ["p-new", "p-old"]);
    // The name is free again for the next time.
    assert_eq!(
        status(tmp.path(), RUNNING).set_aside_as,
        "data-set-aside-from-9.2.0.db"
    );
}

/// The data set aside cannot be put back at start: the start goes on, on
/// the copy that is in place, the file stays, and the person is told which
/// file it is and why.
#[test]
fn data_that_cannot_be_put_back_at_start_stays_in_its_file_and_is_named() {
    let (tmp, path, aside) = gone_as_the_installer_started();
    PUT_BACK_FAILS.with(|f| f.set(true));
    let note = at_start(tmp.path(), &path, RUNNING, 10_000).expect("it is said");
    PUT_BACK_FAILS.with(|f| f.set(false));
    assert_eq!(
        note,
        Note {
            why: Some("the file could not be read".into()),
            ..note_of(What::NotPutBack, Some("data-set-aside-from-9.2.0.db"))
        }
    );
    assert!(aside.is_file());
    assert_eq!(projects(&read_only(&aside)), ["p-new", "p-old"]);
    // Not tried again by itself: the data in use from here on is worked on.
    assert_eq!(going(tmp.path()), None);
    let kept = status(tmp.path(), RUNNING);
    assert_eq!(kept.set_aside.len(), 1);
    assert_eq!(kept.note, Some(note));
}

/// With the data left as it is and the installer never finished, the
/// start says so; nothing of the data was changed, and the copy from
/// before the update stays the one kept.
#[test]
fn a_going_back_with_the_data_kept_that_never_finished_is_said_at_start() {
    let (tmp, path, conn) = in_use_since_an_update();
    let first = status(tmp.path(), RUNNING).copy.expect("the copy").copy;
    handed_to(&conn, BEFORE).unwrap();
    going_handed(tmp.path(), &conn, RUNNING, BEFORE, None, 9_000).unwrap();
    let handed = going(tmp.path()).unwrap();
    assert_eq!((handed.set_aside, handed.digest), (None, None));
    drop(conn);

    let note = at_start(tmp.path(), &path, RUNNING, 10_000).expect("it is said");
    assert_eq!(note, note_of(What::DataAsItWas, None));
    let (before, conn) = start(&tmp, &path, RUNNING, 10_000);
    assert_eq!(before.outcome, Outcome::Nothing);
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert_eq!(setting(&conn, OPENED_BY).as_deref(), Some(RUNNING));
    assert_eq!(status(tmp.path(), RUNNING).copy.unwrap().copy, first);
    assert_eq!(going(tmp.path()), None);
}

/// With the data left as it is and the earlier version having run, there
/// is nothing unfinished to say.
#[test]
fn a_going_back_with_the_data_kept_that_happened_says_nothing() {
    let (tmp, path, conn) = in_use_since_an_update();
    handed_to(&conn, BEFORE).unwrap();
    going_handed(tmp.path(), &conn, RUNNING, BEFORE, None, 9_000).unwrap();
    // The earlier version's page names itself.
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(BEFORE)).unwrap();
    drop(conn);
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 10_000), None);
    assert_eq!(going(tmp.path()), None);
    // And the earlier version itself, where it reads the record.
    let (tmp, path, conn) = in_use_since_an_update();
    handed_to(&conn, BEFORE).unwrap();
    going_handed(tmp.path(), &conn, RUNNING, BEFORE, None, 9_000).unwrap();
    drop(conn);
    assert_eq!(at_start(tmp.path(), &path, BEFORE, 10_000), None);
    assert_eq!(going(tmp.path()), None);
}

/// What the files hold is told apart to the byte, with the log beside the
/// database counted, and a log that is not there the same as an empty one.
#[test]
fn the_data_s_files_are_told_apart_by_what_they_hold() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("data.db");
    let log = tmp.path().join("data.db-wal");
    std::fs::write(&path, b"one").unwrap();
    let alone = files_digest(&path).unwrap();
    assert_eq!(alone.len(), 64);
    std::fs::write(&log, b"").unwrap();
    assert_eq!(files_digest(&path).unwrap(), alone);
    std::fs::write(&log, b"frames").unwrap();
    let with_log = files_digest(&path).unwrap();
    assert_ne!(with_log, alone);
    std::fs::remove_file(&log).unwrap();
    std::fs::write(&path, b"two").unwrap();
    assert_ne!(files_digest(&path).unwrap(), alone);
    // Not the same as the two run together.
    std::fs::write(&path, b"oneframes").unwrap();
    assert_ne!(files_digest(&path).unwrap(), with_log);
    assert!(files_digest(&tmp.path().join("none.db")).is_err());
}

/// A restore whose own undoing fails says so as its own kind of failure,
/// leaves the data whole in its file and the going-back on record, and the
/// next start puts the data back.
#[test]
fn a_restore_that_cannot_be_undone_is_undone_at_the_next_start() {
    let (tmp, path, mut conn) = in_use_since_an_update();
    let copy = status(tmp.path(), RUNNING).copy.expect("the copy").copy;
    // The copy cannot take a ledger record, so the restore fails with the
    // copy in place; and the data set aside cannot be read back.
    Connection::open(folder(tmp.path()).join(&copy.file))
        .unwrap()
        .execute_batch("DROP TABLE ledger_body;")
        .unwrap();
    PUT_BACK_FAILS.with(|f| f.set(true));
    let failed = restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap_err();
    PUT_BACK_FAILS.with(|f| f.set(false));
    let RestoreError::NotPutBack { why, aside } = failed else {
        panic!("the data could not be put back: {failed:?}")
    };
    assert!(
        why.contains("could not be put back either (the file could not be read)"),
        "{why}"
    );
    assert!(why.contains("data-set-aside-from-9.2.0.db"), "{why}");
    assert!(aside.is_file());
    assert_eq!(projects(&read_only(&aside)), ["p-new", "p-old"]);
    // The copy is what the database holds now.
    assert_eq!(projects(&conn), ["p-old"]);
    assert_eq!(going(tmp.path()).unwrap().stage, Stage::Restoring);
    std::mem::forget(conn);

    let note = at_start(tmp.path(), &path, RUNNING, 10_000).expect("it is said");
    assert_eq!(note.what, What::DataPutBack);
    assert_eq!(projects(&db::open(&path).unwrap()), ["p-new", "p-old"]);
    assert!(!aside.exists());
}

/// A copy from an earlier first opening is not put back when the last
/// first opening by this version went without one: it would give back the
/// data from before an earlier update than the one in question.
#[test]
fn an_older_copy_is_not_put_back_when_the_last_one_was_missed() {
    let (tmp, path, conn) = in_use_since_an_update();
    let first = status(tmp.path(), RUNNING).copy.expect("the copy").copy;
    // The version before is put on by hand and used; its page names it.
    db::set_setting(&conn, db::LAST_SEEN_VERSION_KEY, Some(BEFORE)).unwrap();
    add_project(&conn, "p-in-earlier");
    drop(conn);
    // This version again, and its copy cannot be written.
    let dir = folder(tmp.path());
    let in_the_way = dir.join(format!("data-before-{RUNNING}-8000.db.partial"));
    std::fs::create_dir(&in_the_way).unwrap();
    let (again, mut conn) = start(&tmp, &path, RUNNING, 8_000);
    assert!(matches!(again.outcome, Outcome::Missed(_)), "{again:?}");

    let kept = status(tmp.path(), RUNNING);
    let still = kept.copy.expect("the earlier copy stays");
    assert_eq!(still.copy, first);
    assert!(!still.restorable, "it is from before an earlier update");
    let why = still.why_not.expect("and why is said");
    assert!(
        why.starts_with("The copy that is kept is from an earlier time this version first opened the data: the last time, no copy could be kept ("),
        "{why}"
    );
    let refused = unchanged(restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap_err());
    assert!(refused.starts_with(&why), "{refused}");
    assert_eq!(projects(&conn), ["p-in-earlier", "p-new", "p-old"]);
    assert!(status(tmp.path(), RUNNING).set_aside.is_empty());
    assert_eq!(going(tmp.path()), None);
}

/// A copy whose record cannot be written is not left on the disk where
/// nothing lists it and nothing deletes it.
#[test]
fn a_copy_that_cannot_be_recorded_is_not_left_behind() {
    let (tmp, path) = left_by_the_version_before();
    let dir = folder(tmp.path());
    // The record cannot be written: a folder stands where it is written.
    std::fs::create_dir_all(dir.join(format!("{RECORD}.tmp"))).unwrap();
    let before = before_opening(tmp.path(), &path, RUNNING, 5_000);
    let Outcome::Missed(why) = &before.outcome else {
        panic!("the record could not be written: {before:?}")
    };
    assert!(
        why.contains("the record of the copy could not be written"),
        "{why}"
    );
    let left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("data-before-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    // The start goes on all the same.
    assert_eq!(projects(&db::open(&path).unwrap()), ["p-old"]);
}

/// What a start or a restore that was cut short left in the folder is
/// removed at the next start; data set aside and the copy on record never
/// are, and nothing is where the record cannot be read.
#[test]
fn half_written_files_and_copies_nothing_names_are_removed_at_start() {
    let (tmp, path, conn) = in_use_since_an_update();
    drop(conn);
    let dir = folder(tmp.path());
    let copy = status(tmp.path(), RUNNING).copy.expect("the copy").copy;
    let make = |name: &str| std::fs::write(dir.join(name), b"SQLite").unwrap();
    for name in [
        "data-set-aside-from-9.2.0.db.partial",
        "data-set-aside-from-9.2.0.db.partial-journal",
        "data-before-9.3.0-1.db.partial",
        "data-before-9.0.0-1.db",
        "data-set-aside-from-9.1.0.db",
        "notes.txt",
    ] {
        make(name);
    }
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 10_000), None);
    let mut left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    let mut expected = vec![
        copy.file.clone(),
        "data-set-aside-from-9.1.0.db".to_string(),
        RECORD.to_string(),
        "notes.txt".to_string(),
    ];
    expected.sort();
    assert_eq!(left, expected);

    // A record that cannot be read names nothing, and that is not taken
    // to mean that no copy is kept.
    std::fs::write(dir.join(RECORD), b"{ not json").unwrap();
    make("data-before-9.0.0-1.db");
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 11_000), None);
    assert!(dir.join(&copy.file).is_file());
    assert!(dir.join("data-before-9.0.0-1.db").is_file());
    // Without the folder there is nothing to do, and none is made.
    let empty = TempDir::new().unwrap();
    assert_eq!(
        at_start(empty.path(), &empty.path().join(db::DB_FILE), RUNNING, 1),
        None
    );
    assert!(!folder(empty.path()).exists());
}

/// Data set aside is made the data again when asked: at the next start,
/// the data as it is then is first set aside whole under a name of its
/// own, and the file asked for takes its place and is gone as a file.
#[test]
fn data_set_aside_is_put_back_at_the_next_start_when_asked() {
    let (tmp, path, aside) = gone_as_the_installer_started();
    {
        // The earlier version worked on the copy it was given.
        let earlier = Connection::open(&path).unwrap();
        add_project(&earlier, "p-in-earlier");
        db::set_setting(&earlier, db::LAST_SEEN_VERSION_KEY, Some(BEFORE)).unwrap();
    }
    // This version is installed again and runs on that data.
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 10_000), None);
    let (_, conn) = start(&tmp, &path, RUNNING, 10_000);
    assert_eq!(projects(&conn), ["p-in-earlier", "p-old"]);
    // Time has gone by on it since the data was set aside.
    marker::DbPlace(&conn)
        .write(&marker::seal(
            "database",
            INSTALL,
            Marker {
                first: 1_000,
                latest: 8_000,
            },
        ))
        .unwrap();
    let asked = "data-set-aside-from-9.2.0.db";
    assert_eq!(status(tmp.path(), RUNNING).put_back, None);

    // Not a file of ours, or not there: refused, and nothing is asked.
    for other in ["../corelens.db", "kept.json", "data-set-aside-from-x.db"] {
        let refused = ask_put_back(tmp.path(), other).unwrap_err();
        assert!(refused.contains("is not data set aside here"), "{refused}");
    }
    ask_put_back(tmp.path(), asked).unwrap();
    assert_eq!(status(tmp.path(), RUNNING).put_back.as_deref(), Some(asked));
    // Nothing has been changed yet, and the file is not deleted meanwhile.
    assert_eq!(projects(&conn), ["p-in-earlier", "p-old"]);
    let refused = delete_set_aside(tmp.path(), asked).unwrap_err();
    assert!(
        refused.contains("is put back as your data when Corelens next starts"),
        "{refused}"
    );
    assert!(aside.is_file());
    // Called off, and asked again.
    call_off_put_back(tmp.path()).unwrap();
    assert_eq!(status(tmp.path(), RUNNING).put_back, None);
    drop(conn);
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 11_000), None);
    assert_eq!(
        projects(&Connection::open(&path).unwrap()),
        ["p-in-earlier", "p-old"]
    );
    ask_put_back(tmp.path(), asked).unwrap();

    let note = at_start(tmp.path(), &path, RUNNING, 12_000).expect("it is said");
    assert_eq!(
        note,
        Note {
            at_ms: 12_000,
            what: What::PutBackAsAsked,
            from: None,
            to: None,
            file: Some(asked.into()),
            set_aside: Some("data-set-aside-from-9.2.0-2.db".into()),
            why: None,
        }
    );
    assert!(!aside.exists(), "the file asked for is the data now");
    let dir = folder(tmp.path());
    let was = read_only(&dir.join("data-set-aside-from-9.2.0-2.db"));
    assert_eq!(integrity(&was), "ok");
    assert_eq!(projects(&was), ["p-in-earlier", "p-old"]);
    drop(was);
    let (_, conn) = start(&tmp, &path, RUNNING, 12_000);
    assert_eq!(integrity(&conn), "ok");
    assert_eq!(projects(&conn), ["p-new", "p-old"]);
    assert_eq!(schema_of(&conn), Some(db::SCHEMA_VERSION));
    // The data put back is older than the data it replaced: the trial's
    // start and the latest time seen did not go back with it.
    assert_eq!(
        held_marker(&conn),
        Some((
            INSTALL.to_string(),
            Marker {
                first: 1_000,
                latest: 8_000
            }
        ))
    );
    let kept = status(tmp.path(), RUNNING);
    assert_eq!(kept.put_back, None, "done once");
    assert_eq!(kept.note, Some(note.clone()));
    let listed: Vec<&str> = kept.set_aside.iter().map(|f| f.file.as_str()).collect();
    assert_eq!(listed, ["data-set-aside-from-9.2.0-2.db"]);
    // On record in the data that is back, whose ledger still verifies.
    on_record(&conn, &note, RUNNING);
    assert_eq!(kinds(&conn), ["first", "second", "third", PUT_BACK_KIND]);
    assert!(ledger::verify(&conn, ledger::APP_CHAIN).unwrap().ok());
    let records = ledger::records(&conn, ledger::APP_CHAIN).unwrap();
    assert_eq!(records[3].2, ledger::ENGINEER);
    assert_eq!(records[3].3["file"], asked);
    assert_eq!(
        records[3].3["setAsideFile"],
        "data-set-aside-from-9.2.0-2.db"
    );
    drop(conn);
    assert_eq!(at_start(tmp.path(), &path, RUNNING, 13_000), None);
}

/// Data a newer version set aside is not made this version's data, and
/// data that cannot be set aside first is not replaced.
#[test]
fn data_set_aside_is_not_put_back_where_it_cannot_be_this_version_s_data() {
    let (tmp, path, aside) = gone_as_the_installer_started();
    let asked = "data-set-aside-from-9.2.0.db";
    Connection::open(&aside)
        .unwrap()
        .execute_batch(&format!(
            "UPDATE schema_info SET version = {};",
            db::SCHEMA_VERSION + 1
        ))
        .unwrap();
    let refused = ask_put_back(tmp.path(), asked).unwrap_err();
    assert!(
        refused.contains("a newer version of Corelens set it aside"),
        "{refused}"
    );
    assert_eq!(status(tmp.path(), RUNNING).put_back, None);

    // Asked while it could be, and unreadable by the time of the start:
    // the data stays as it is, and why is said.
    Connection::open(&aside)
        .unwrap()
        .execute_batch(&format!(
            "UPDATE schema_info SET version = {};",
            db::SCHEMA_VERSION
        ))
        .unwrap();
    // The going-back itself is seen to first, by a start of the version
    // gone back to.
    assert_eq!(at_start(tmp.path(), &path, BEFORE, 10_000), None);
    ask_put_back(tmp.path(), asked).unwrap();
    PUT_BACK_FAILS.with(|f| f.set(true));
    let note = at_start(tmp.path(), &path, RUNNING, 11_000).expect("it is said");
    PUT_BACK_FAILS.with(|f| f.set(false));
    assert_eq!(note.what, What::NotPutBackAsAsked);
    assert_eq!(note.file.as_deref(), Some(asked));
    assert!(
        note.why
            .as_deref()
            .is_some_and(|why| why.contains("the file could not be read")),
        "{note:?}"
    );
    assert!(aside.is_file(), "the file asked for is as it was");
    assert_eq!(projects(&Connection::open(&path).unwrap()), ["p-old"]);
    assert_eq!(
        status(tmp.path(), RUNNING).put_back,
        None,
        "not tried again"
    );
    // Nothing was changed, so nothing goes on record.
    let conn = db::open(&path).unwrap();
    let before = kinds(&conn);
    on_record(&conn, &note, RUNNING);
    assert_eq!(kinds(&conn), before);
}

/// A kept file says its size and where the ledger stood in it, for the
/// record made when it is deleted.
#[test]
fn a_kept_file_is_described_before_it_is_deleted() {
    let (tmp, _path, aside) = gone_as_the_installer_started();
    let said = described(tmp.path(), "data-set-aside-from-9.2.0.db").expect("described");
    assert_eq!(said["file"], "data-set-aside-from-9.2.0.db");
    assert_eq!(said["bytes"], std::fs::metadata(&aside).unwrap().len());
    assert_eq!(said["head"]["seq"], 3);
    assert_eq!(said["head"]["hash"].as_str().map(str::len), Some(64));
    let copy = copy_file(tmp.path()).expect("a copy is kept");
    assert_eq!(described(tmp.path(), &copy).unwrap()["head"]["seq"], 2);
    for other in ["../corelens.db", "kept.json", "data-set-aside-from-x.db"] {
        assert_eq!(described(tmp.path(), other), None, "{other}");
    }
}

/// A chain that is only in the data set aside is named in the restore's
/// record with the head it had.
#[test]
fn a_restore_names_every_chain_that_ends_earlier_in_the_copy() {
    let (tmp, _path, mut conn) = in_use_since_an_update();
    for kind in ["change_applied", "change_verified"] {
        ledger::append(
            &conn,
            &ledger::project_chain("p-new"),
            &ledger::Record {
                at_ms: 6_000,
                kind: kind.into(),
                project_id: Some("p-new".into()),
                actor: ledger::ENGINEER.into(),
                body: serde_json::json!({ "what": kind }),
            },
        )
        .unwrap();
    }
    restore(&mut conn, tmp.path(), RUNNING, BEFORE, 9_000).unwrap();
    let records = ledger::records(&conn, ledger::APP_CHAIN).unwrap();
    let body = &records.last().unwrap().3;
    assert_eq!(body["setAsideRecords"], 3);
    let chains = body["setAsideChains"].as_array().unwrap();
    let named: Vec<(&str, i64, i64)> = chains
        .iter()
        .map(|c| {
            (
                c["chain"].as_str().unwrap(),
                c["head"]["seq"].as_i64().unwrap(),
                c["endsAtHere"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(named, [("app", 3, 2), ("project:p-new", 2, 0)]);
    assert!(chains
        .iter()
        .all(|c| c["head"]["hash"].as_str().is_some_and(|h| h.len() == 64)));
}

/// One copy of the application at a time has the data folder: a second
/// finds it taken, for as long as the first holds it.
#[test]
fn a_second_copy_running_finds_the_data_folder_taken() {
    let tmp = TempDir::new().unwrap();
    let Taken::Mine(first) = take(tmp.path()) else {
        panic!("the first copy has it")
    };
    assert!(matches!(take(tmp.path()), Taken::Another));
    drop(first);
    assert!(matches!(take(tmp.path()), Taken::Mine(_)));
    // A folder that is not there cannot be asked.
    assert!(matches!(take(&tmp.path().join("none")), Taken::Unknown(_)));
}

/// The marker a restored database is to hold: neither time ever goes back.
#[test]
fn the_trial_marker_never_goes_back_with_a_restore() {
    let seal =
        |install: &str, first, latest| marker::seal("database", install, Marker { first, latest });
    let other = "fedcba9876543210fedcba9876543210";
    let open = |text: &str| marker::open("database", text).expect("a marker that opens");
    // The usual case: the copy's marker saw less time.
    let now = seal(INSTALL, 1_000, 5_000);
    let then = seal(INSTALL, 1_000, 2_000);
    let kept = marker::never_back(Some(&now), Some(&then)).unwrap();
    assert_eq!(kept, now);
    // A copy that had seen a later time, or an earlier first start, gives
    // those: the later of one and the earlier of the other.
    let then = seal(other, 400, 7_000);
    let (install, held) = open(&marker::never_back(Some(&now), Some(&then)).unwrap());
    assert_eq!(
        (install.as_str(), held),
        (
            other,
            Marker {
                first: 400,
                latest: 7_000
            }
        )
    );
    let then = seal(other, 3_000, 4_000);
    let (install, held) = open(&marker::never_back(Some(&now), Some(&then)).unwrap());
    assert_eq!(
        (install.as_str(), held),
        (
            INSTALL,
            Marker {
                first: 1_000,
                latest: 5_000
            }
        )
    );
    // The copy held none, or one that does not open: the marker as it was.
    assert_eq!(marker::never_back(Some(&now), None), Some(now.clone()));
    assert_eq!(
        marker::never_back(Some(&now), Some("not a marker")),
        Some(now.clone())
    );
    // A marker that was damaged stays damaged: a restore clears nothing.
    let good = seal(INSTALL, 1, 2);
    assert_eq!(
        marker::never_back(Some("damaged"), Some(&good)),
        Some("damaged".to_string())
    );
    // Nothing before: what the copy brought stays.
    assert_eq!(marker::never_back(None, Some(&good)), Some(good));
    assert_eq!(marker::never_back(None, None), None);
}
