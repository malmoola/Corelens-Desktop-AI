//! The licence state, its gates, the trial's markers, tampering and the
//! clock. Every key here is made at run time; every licence is signed by it.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use corelens_licence::ed25519_dalek::SigningKey;
use corelens_licence::{Date, Licence, MachineCode};
use rusqlite::Connection;

use super::marker::{self, DbPlace, Place, Read};
use super::*;

const DAY: i64 = 86_400;
/// 2026-12-04 00:00 UTC.
const T0: i64 = 1_796_342_400;

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn random_key() -> SigningKey {
    let mut seed = [0u8; 32];
    seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    SigningKey::from_bytes(&seed)
}

/// The identifier of the computer the tests run "on", and of another one.
/// Made up: neither is any computer's.
const HERE_ID: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
const ELSEWHERE_ID: &str = "00112233445566778899aabbccddeeff";

/// A computer whose identifier the test sets, or makes unreadable.
struct TestMachine(Mutex<Result<String, String>>);

impl machine::MachineSource for TestMachine {
    fn os_id(&self) -> Result<String, String> {
        self.0.lock().unwrap().clone()
    }
}

fn licence(expiry: &str) -> Licence {
    licence_for(expiry, HERE_ID)
}

fn licence_for(expiry: &str, os_id: &str) -> Licence {
    Licence {
        version: corelens_licence::VERSION,
        id: "LIC-TEST-1".into(),
        customer: "Example Co".into(),
        seats: 5,
        issued: Date::parse("2026-01-01").unwrap(),
        expiry: Date::parse(expiry).unwrap(),
        features: vec!["ai".into(), "collection".into()],
        machine: MachineCode::from_os_id(os_id).to_string(),
    }
}

/// An install in a scratch data folder, on a clock the test moves.
struct Rig {
    dir: tempfile::TempDir,
    db: Mutex<Connection>,
    clock: Arc<TestClock>,
    key: SigningKey,
    keychain: Option<Arc<keyring::Entry>>,
    machine: Arc<TestMachine>,
    mono: Instant,
}

impl Rig {
    fn new() -> Rig {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        Rig {
            dir: tempfile::tempdir().unwrap(),
            db: Mutex::new(conn),
            clock: Arc::new(TestClock(AtomicI64::new(T0))),
            key: random_key(),
            keychain: None,
            machine: Arc::new(TestMachine(Mutex::new(Ok(HERE_ID.into())))),
            mono: Instant::now(),
        }
    }

    /// A keychain entry of the rig's own, held in memory. Built directly
    /// rather than by making the mock the process's default keychain: that
    /// default is one for the whole test process, and every other test in it
    /// asking for the system keychain would have been given the mock or not
    /// depending on which tests had run before it.
    fn with_keychain(mut self) -> Rig {
        let mock = keyring::mock::default_credential_builder()
            .build(None, "Corelens licence test", marker::KEYCHAIN_ACCOUNT)
            .unwrap();
        self.keychain = Some(Arc::new(keyring::Entry::new_with_credential(mock)));
        self
    }

    /// The application as it starts: a fresh `Licensing` over the same
    /// data folder, database and keychain.
    fn start(&self) -> Licensing {
        let l = Licensing::new(
            self.dir.path().to_path_buf(),
            self.key.verifying_key(),
            self.clock.clone(),
            self.machine.clone(),
            self.keychain.clone(),
        );
        l.check_at(&self.db, self.keychain.is_some(), self.mono);
        l
    }

    fn set_now(&self, secs: i64) {
        self.clock.0.store(secs, Ordering::SeqCst);
    }

    fn signed(&self, expiry: &str) -> String {
        corelens_licence::sign(&licence(expiry), &self.key).unwrap()
    }

    /// A genuine licence issued for another computer.
    fn signed_elsewhere(&self, expiry: &str) -> String {
        corelens_licence::sign(&licence_for(expiry, ELSEWHERE_ID), &self.key).unwrap()
    }

    /// This computer now reads as `id`, or as unreadable.
    fn set_machine(&self, id: Result<&str, &str>) {
        *self.machine.0.lock().unwrap() = id.map(str::to_string).map_err(str::to_string);
    }

    fn put_licence(&self, text: &str) {
        std::fs::write(self.dir.path().join(LICENCE_FILE), text).unwrap();
    }

    fn marker_file(&self) -> std::path::PathBuf {
        self.dir.path().join(marker::FILE)
    }
}

const GATED: &[Action] = &[
    Action::Collection,
    Action::Crawl,
    Action::Backup,
    Action::AiChat,
    Action::AiTool,
    Action::Diagnose,
    Action::Investigation,
    Action::LiveSession,
    Action::Proposal,
    Action::Change,
    Action::LivePath,
    Action::Edit,
    Action::Check,
    Action::Sweep,
    Action::Connect,
    Action::Export,
    Action::RestoreData,
];

fn assert_read_only(l: &Licensing) {
    let v = l.view();
    assert!(v.read_only, "{v:?}");
    for a in GATED {
        let refused = l.permit(*a).expect_err("refused while read-only");
        assert!(refused.contains("read-only"), "{refused}");
        assert!(
            refused.contains("Settings → Licence"),
            "says how to load a licence: {refused}"
        );
        assert!(refused.contains("nothing has been removed"), "{refused}");
    }
}

fn assert_permits_all(l: &Licensing) {
    let v = l.view();
    assert!(!v.read_only, "{v:?}");
    for a in GATED {
        assert_eq!(l.permit(*a), Ok(()), "{a:?}");
    }
}

// ---------------------------------------------------------------- states

#[test]
fn a_first_start_is_a_fourteen_day_trial() {
    let rig = Rig::new();
    let l = rig.start();
    let v = l.view();
    assert_eq!(v.state, Standing::Trial);
    assert_eq!(v.days_left, Some(14));
    assert_eq!(v.trial_ends.as_deref(), Some("2026-12-17"));
    assert_permits_all(&l);

    rig.set_now(T0 + 13 * DAY + 3_600);
    let v = rig.start().view();
    assert_eq!(
        (v.state, v.days_left),
        (Standing::Trial, Some(1)),
        "the last day"
    );
}

#[test]
fn the_trial_ends_after_fourteen_days_and_the_app_is_read_only() {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 14 * DAY);
    let l = rig.start();
    let v = l.view();
    assert_eq!(v.state, Standing::TrialOver);
    assert_read_only(&l);
    let refused = l.permit(Action::Crawl).unwrap_err();
    assert!(
        refused.contains("14-day trial ended on 2026-12-17") && refused.contains("start a crawl"),
        "{refused}"
    );
}

#[test]
fn a_licence_far_from_expiry_is_licensed_with_its_details() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2027-12-31"));
    let l = rig.start();
    let v = l.view();
    assert_eq!(v.state, Standing::Licensed);
    assert_eq!(v.customer.as_deref(), Some("Example Co"));
    assert_eq!(v.licence_id.as_deref(), Some("LIC-TEST-1"));
    assert_eq!(v.expiry.as_deref(), Some("2027-12-31"));
    assert_eq!(v.seats, Some(5));
    assert_eq!(v.features, vec!["ai".to_string(), "collection".to_string()]);
    assert_permits_all(&l);

    // Long after the trial would have ended, the licence still holds.
    rig.set_now(T0 + 200 * DAY);
    assert_permits_all(&rig.start());
}

#[test]
fn within_fourteen_days_of_expiry_it_warns_and_still_permits() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2026-12-18"));
    let v = rig.start().view();
    assert_eq!((v.state, v.days_left), (Standing::Expiring, Some(14)));
    rig.put_licence(&rig.signed("2026-12-19"));
    assert_eq!(
        rig.start().view().state,
        Standing::Licensed,
        "fifteen days out is not yet expiring"
    );
    rig.put_licence(&rig.signed("2026-12-04"));
    let l = rig.start();
    assert_eq!(
        (l.view().state, l.view().days_left),
        (Standing::Expiring, Some(0)),
        "the expiry date itself still holds"
    );
    assert_permits_all(&l);
}

#[test]
fn an_expired_licence_after_the_trial_is_read_only_and_names_the_licence() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2026-12-31"));
    rig.start();
    rig.set_now(T0 + 40 * DAY);
    let l = rig.start();
    let v = l.view();
    assert_eq!(v.state, Standing::Expired);
    assert_eq!(v.customer.as_deref(), Some("Example Co"));
    assert_read_only(&l);
    let refused = l.permit(Action::AiChat).unwrap_err();
    assert!(
        refused.contains("the licence for Example Co expired on 2026-12-31"),
        "{refused}"
    );
}

#[test]
fn nothing_is_permitted_before_the_first_check() {
    let rig = Rig::new();
    let l = Licensing::new(
        rig.dir.path().to_path_buf(),
        rig.key.verifying_key(),
        rig.clock.clone(),
        rig.machine.clone(),
        None,
    );
    assert!(l.permit(Action::Collection).is_err());
}

// ---------------------------------------------------------------- loading

#[test]
fn loading_a_licence_ends_read_only_and_a_bad_one_is_refused_with_the_reason() {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 20 * DAY);
    let l = rig.start();
    assert_read_only(&l);

    let mut forged = licence("2099-12-31");
    forged.customer = "Someone Else".into();
    let other = corelens_licence::sign(&forged, &random_key()).unwrap();
    let refused = l.install(&rig.db, &other).unwrap_err();
    assert!(
        refused.message.contains("signature does not match"),
        "{refused}"
    );
    assert_eq!(refused.kind, "signature");
    assert!(
        !rig.dir.path().join(LICENCE_FILE).exists(),
        "a refused file is not kept"
    );

    let old = l.install(&rig.db, &rig.signed("2026-12-20")).unwrap_err();
    assert!(old.message.contains("expired on 2026-12-20"), "{old}");
    assert_eq!(
        (old.kind, old.expiry.as_deref()),
        ("expired", Some("2026-12-20"))
    );

    let v = l.install(&rig.db, &rig.signed("2027-12-31")).unwrap();
    assert_eq!(v.state, Standing::Licensed);
    assert_permits_all(&l);
    assert!(rig.dir.path().join(LICENCE_FILE).exists());
    // And it is what the next start reads.
    assert_eq!(rig.start().view().state, Standing::Licensed);
}

// ---------------------------------------------------------------- hardening

/// Every key a person might try in the settings or the database, and the
/// application stays read-only: the state is read from neither.
#[test]
fn no_setting_or_database_row_unlocks_anything() {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 30 * DAY);
    rig.start();
    {
        let conn = rig.db.lock().unwrap();
        let future = (T0 + 365 * DAY).to_string();
        for (k, v) in [
            ("licensed", "true"),
            ("licenced", "1"),
            ("licence", "{\"customer\":\"Me\",\"expiry\":\"2099-12-31\"}"),
            ("license", "valid"),
            ("licenceState", "licensed"),
            ("licenceStatus", "licensed"),
            ("licenceExpiry", "2099-12-31"),
            ("licenseExpiry", "2099-12-31"),
            ("readOnly", "0"),
            ("trial", "active"),
            ("trialStart", future.as_str()),
            ("trialStarted", "2099-01-01"),
            ("trialEnds", "2099-12-31"),
            ("trialDaysLeft", "9999"),
            ("installedAt", future.as_str()),
        ] {
            crate::db::set_setting(&conn, k, Some(v)).unwrap();
        }
        // A marker row written by hand, with a later first start.
        let forged = marker::seal(
            "database",
            &"0".repeat(32),
            marker::Marker {
                first: T0 + 29 * DAY,
                latest: T0 + 29 * DAY,
            },
        );
        let forged = forged.replacen(&"0".repeat(32), &"1".repeat(32), 1);
        conn.execute("UPDATE licence_marker SET value = ?1", [forged])
            .unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO licence_marker (place, value) VALUES ('licensed', 'true')",
            [],
        )
        .unwrap();
    }
    let l = rig.start();
    assert_eq!(l.view().state, Standing::TrialOver);
    assert_read_only(&l);
    // The module reads no setting at all.
    for (name, src) in [
        ("mod.rs", include_str!("mod.rs")),
        ("marker.rs", include_str!("marker.rs")),
    ] {
        for reader in [
            "all_settings",
            "get_setting",
            "app_settings",
            "project_settings",
        ] {
            assert!(!src.contains(reader), "{name} reads {reader}");
        }
    }
}

#[test]
fn a_marker_with_its_times_changed_fails_its_tag() {
    let text = marker::seal(
        "file",
        &marker::new_install_id(),
        marker::Marker {
            first: T0,
            latest: T0 + 5,
        },
    );
    assert!(marker::open("file", &text).is_some());
    assert!(
        marker::open("database", &text).is_none(),
        "a marker is tagged for its own place"
    );
    let later = text.replacen(&T0.to_string(), &(T0 + 10 * DAY).to_string(), 1);
    assert!(marker::open("file", &later).is_none());
    let mut chars: Vec<char> = text.chars().collect();
    let last = chars.len() - 1;
    chars[last] = if chars[last] == '0' { '1' } else { '0' };
    assert!(
        marker::open("file", &chars.into_iter().collect::<String>()).is_none(),
        "a changed tag"
    );
    assert!(marker::open("file", "").is_none());
}

#[test]
fn the_trial_start_is_kept_in_the_database_the_file_and_the_keychain() {
    let rig = Rig::new().with_keychain();
    rig.start();
    let db = match DbPlace(&rig.db.lock().unwrap()).read() {
        Read::Present(t) => t,
        other => panic!("{other:?}"),
    };
    let file = std::fs::read_to_string(rig.marker_file()).unwrap();
    let kept = rig.keychain.as_ref().unwrap().get_password().unwrap();
    assert_eq!(marker::open("database", &db).unwrap().1.first, T0);
    assert_eq!(marker::open("file", &file).unwrap().1.first, T0);
    assert_eq!(marker::open("keychain", &kept).unwrap().1.first, T0);
}

#[test]
fn a_deleted_marker_never_extends_the_trial() {
    let rig = Rig::new().with_keychain();
    rig.start();
    rig.set_now(T0 + 15 * DAY);
    // The file and the database's marker removed: the keychain's remains.
    std::fs::remove_file(rig.marker_file()).unwrap();
    rig.db
        .lock()
        .unwrap()
        .execute("DELETE FROM licence_marker", [])
        .unwrap();
    let l = rig.start();
    assert_eq!(l.view().state, Standing::TrialOver);
    // And the places are written back with the first start.
    let file = std::fs::read_to_string(rig.marker_file()).unwrap();
    assert_eq!(marker::open("file", &file).unwrap().1.first, T0);

    // The keychain's removed instead: the file's remains.
    rig.keychain.as_ref().unwrap().delete_credential().unwrap();
    rig.db
        .lock()
        .unwrap()
        .execute("DELETE FROM licence_marker", [])
        .unwrap();
    assert_eq!(rig.start().view().state, Standing::TrialOver);
}

#[test]
fn a_marker_replaced_by_a_later_one_never_extends_the_trial() {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 15 * DAY);
    // A genuine marker from a fresh install, put in the file's place.
    let fresh = marker::seal(
        "file",
        &marker::new_install_id(),
        marker::Marker {
            first: T0 + 15 * DAY,
            latest: T0 + 15 * DAY,
        },
    );
    std::fs::write(rig.marker_file(), fresh).unwrap();
    assert_eq!(
        rig.start().view().state,
        Standing::TrialOver,
        "the earliest valid first start wins"
    );
}

#[test]
fn markers_that_are_all_damaged_end_the_trial_rather_than_restart_it() {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 2 * DAY);
    std::fs::write(rig.marker_file(), "corelens-trial-v1;garbage").unwrap();
    rig.db
        .lock()
        .unwrap()
        .execute(
            "UPDATE licence_marker SET value = 'corelens-trial-v1;x;1;2;00'",
            [],
        )
        .unwrap();
    let l = rig.start();
    assert_eq!(l.view().state, Standing::TrialOver);
    assert_read_only(&l);
    // One damaged beside one valid: the valid one is used.
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 2 * DAY);
    std::fs::write(rig.marker_file(), "not a marker").unwrap();
    let v = rig.start().view();
    assert_eq!((v.state, v.days_left), (Standing::Trial, Some(12)));
}

#[test]
fn a_clock_turned_back_uses_the_latest_time_seen() {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 20 * DAY);
    assert_eq!(rig.start().view().state, Standing::TrialOver);
    // Back to the first day: the latest time seen is used, and said.
    rig.set_now(T0 + DAY);
    let l = rig.start();
    let v = l.view();
    assert_eq!(v.state, Standing::TrialOver);
    assert!(v.clock_back, "{v:?}");
    assert_read_only(&l);

    // A licence that has expired by the latest time seen stays expired.
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2026-12-31"));
    rig.start();
    rig.set_now(T0 + 40 * DAY);
    assert_eq!(rig.start().view().state, Standing::Expired);
    rig.set_now(T0 + 10 * DAY);
    assert_eq!(rig.start().view().state, Standing::Expired);
}

#[test]
fn a_clock_that_goes_back_by_less_than_a_day_is_believed() {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 5 * DAY);
    rig.start();
    rig.set_now(T0 + 5 * DAY - 3 * 3_600);
    let v = rig.start().view();
    assert!(!v.clock_back);
    assert_eq!(v.state, Standing::Trial);
}

/// A clock set back and left there does not stop the trial: the time the
/// application runs is still counted, and kept across a restart.
#[test]
fn while_the_clock_is_behind_the_running_time_still_counts() {
    let rig = Rig::new();
    // Installed on a clock a year ahead, then set back to the real date.
    rig.set_now(T0 + 365 * DAY);
    rig.start();
    rig.set_now(T0);
    let l = rig.start();
    let v = l.view();
    assert!(v.clock_back, "{v:?}");
    assert_eq!((v.state, v.days_left), (Standing::Trial, Some(14)));

    // A week of running, the clock still a year behind.
    let week = rig.mono + Duration::from_secs(7 * DAY as u64);
    rig.set_now(T0 + 7 * DAY);
    l.check_at(&rig.db, false, week);
    let v = l.view();
    assert_eq!((v.state, v.days_left), (Standing::Trial, Some(7)), "{v:?}");
    // Kept: a restart on the same clock still counts the week.
    assert_eq!(rig.start().view().days_left, Some(7));

    // Another week: the trial is over, and stays over after a restart.
    let fortnight = week + Duration::from_secs(7 * DAY as u64);
    rig.set_now(T0 + 14 * DAY);
    l.check_at(&rig.db, false, fortnight);
    assert_read_only(&l);
    assert_eq!(rig.start().view().state, Standing::TrialOver);

    // A licence's expiry is reached the same way.
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2027-01-10"));
    rig.start();
    rig.set_now(T0 + 30 * DAY);
    rig.start();
    rig.set_now(T0);
    let l = rig.start();
    assert_eq!(l.view().state, Standing::Expiring);
    rig.set_now(T0 + 10 * DAY);
    l.check_at(
        &rig.db,
        false,
        rig.mono + Duration::from_secs(10 * DAY as u64),
    );
    assert_eq!(l.view().state, Standing::Expired);
}

/// A clock that jumps far ahead for a while and is put right does not leave
/// its jump behind: the latest time seen moves only as far as the running
/// time vouches for.
#[test]
fn a_clock_that_jumps_ahead_while_running_is_not_kept() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2027-12-31"));
    let l = rig.start();
    assert_eq!(l.view().state, Standing::Licensed);

    // An hour on, the clock reads more than two years ahead.
    let hour = rig.mono + Duration::from_secs(3_600);
    rig.set_now(T0 + 900 * DAY);
    l.check_at(&rig.db, false, hour);

    // Two hours on, it is right again.
    let two = rig.mono + Duration::from_secs(7_200);
    rig.set_now(T0 + 7_200);
    l.check_at(&rig.db, false, two);
    let v = l.view();
    assert_eq!(v.state, Standing::Licensed, "{v:?}");
    assert!(!v.clock_back, "{v:?}");
    // And at the next start.
    let v = rig.start().view();
    assert_eq!(
        (v.state, v.clock_back),
        (Standing::Licensed, false),
        "{v:?}"
    );
    // A licence loaded now is judged by the right date.
    assert!(l.install(&rig.db, &rig.signed("2027-06-30")).is_ok());
}

// ---------------------------------------------------------------- while running

/// The markers deleted while the application runs: the check an hour later
/// still knows the first start, and writes it back.
#[test]
fn markers_deleted_while_running_never_restart_the_trial() {
    let rig = Rig::new().with_keychain();
    let l = rig.start();
    let day13 = rig.mono + Duration::from_secs(13 * DAY as u64);
    rig.set_now(T0 + 13 * DAY);
    l.check_at(&rig.db, false, day13);
    assert_eq!(l.view().days_left, Some(1));

    std::fs::remove_file(rig.marker_file()).unwrap();
    rig.db
        .lock()
        .unwrap()
        .execute("DELETE FROM licence_marker", [])
        .unwrap();
    let later = day13 + Duration::from_secs(3_600);
    rig.set_now(T0 + 13 * DAY + 3_600);
    l.check_at(&rig.db, false, later);
    let v = l.view();
    assert_eq!((v.state, v.days_left), (Standing::Trial, Some(1)), "{v:?}");
    let file = std::fs::read_to_string(rig.marker_file()).unwrap();
    assert_eq!(
        marker::open("file", &file).unwrap().1.first,
        T0,
        "the first start is written back"
    );

    let over = later + Duration::from_secs(DAY as u64);
    rig.set_now(T0 + 14 * DAY + 3_600);
    l.check_at(&rig.db, false, over);
    assert_read_only(&l);
}

#[test]
fn a_licence_replaced_by_a_tampered_one_is_read_only_at_the_next_check() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2027-12-31"));
    rig.start();
    rig.set_now(T0 + 30 * DAY);
    let l = rig.start();
    assert_permits_all(&l);

    // The file is swapped for one with its expiry pushed out by hand.
    let genuine = rig.signed("2027-12-31");
    let envelope: serde_json::Value = serde_json::from_str(&genuine).unwrap();
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let payload =
        String::from_utf8(b64.decode(envelope["payload"].as_str().unwrap()).unwrap()).unwrap();
    let changed = payload.replace("2027-12-31", "2099-12-31");
    let tampered = serde_json::json!({ "format": envelope["format"], "payload": b64.encode(changed), "signature": envelope["signature"] });
    rig.put_licence(&tampered.to_string());

    // Not yet: the state is held in memory until the next check.
    let soon = rig.mono + Duration::from_secs(60);
    rig.set_now(T0 + 30 * DAY + 60);
    assert!(!l.due_at(soon));
    assert_permits_all(&l);

    // An hour on, the check is due and finds the file changed.
    let hour = rig.mono + Duration::from_secs(3_600);
    rig.set_now(T0 + 30 * DAY + 3_600);
    assert!(l.due_at(hour));
    l.check_at(&rig.db, false, hour);
    let v = l.view();
    assert_eq!(v.state, Standing::TrialOver);
    assert!(
        v.problem
            .as_deref()
            .is_some_and(|p| p.contains("signature does not match")),
        "{v:?}"
    );
    assert_read_only(&l);
}

#[test]
fn waking_from_sleep_or_a_changed_clock_makes_a_check_due() {
    let rig = Rig::new();
    let l = rig.start();
    // Asleep for three hours: the monotonic clock saw two minutes.
    rig.set_now(T0 + 3 * 3_600);
    assert!(l.due_at(rig.mono + Duration::from_secs(120)));
    // The clock set back an hour, five minutes after the last check.
    rig.set_now(T0 - 3_600);
    assert!(l.due_at(rig.mono + Duration::from_secs(300)));
    // Neither: ten minutes on both clocks.
    rig.set_now(T0 + 600);
    assert!(!l.due_at(rig.mono + Duration::from_secs(600)));
}

// ---------------------------------------------------------------- the gates in the app

fn read_only_licensing() -> Arc<Licensing> {
    let rig = Rig::new();
    rig.start();
    rig.set_now(T0 + 30 * DAY);
    let l = rig.start();
    assert_read_only(&l);
    Arc::new(l)
}

/// An assistant's tool that reaches a device is refused before anything
/// is dialled; one that only reads the project still answers.
#[tokio::test]
async fn the_bridge_refuses_device_tools_and_answers_reads_while_read_only() {
    use crate::mcp::fake_device::FakeDevice;
    use crate::mcp::{execute, Host, Source};
    let dev = FakeDevice::start().await;
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    state.licence = read_only_licensing();
    let emit = |_: &crate::mcp::Activity| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = Host {
        state: &state,
        templates: None,
        ssh_port: dev.port,
        emit: &emit,
        changes: None,
        emit_change: &emit_change,
        source: Source::Mcp { client: None },
        app: None,
    };
    for (tool, args) in [
        (
            "run_show_command",
            serde_json::json!({ "target": "SW1", "command": "show version" }),
        ),
        (
            "run_diagnostic",
            serde_json::json!({ "scope": "device", "targets": ["SW1"] }),
        ),
        (
            "propose_config_change",
            serde_json::json!({ "target": "SW1", "lines": ["interface Gi0/1", "description test"] }),
        ),
        (
            "propose_save_config",
            serde_json::json!({ "target": "SW1" }),
        ),
        (
            "propose_device_command",
            serde_json::json!({ "target": "SW1", "commands": ["clear counters"], "reason": "test" }),
        ),
        (
            "propose_investigation",
            serde_json::json!({ "devices": ["SW1"], "reason": "test" }),
        ),
    ] {
        let out = execute(&host, tool, args).await;
        assert!(
            out.is_error && out.text.contains("read-only"),
            "{tool}: {}",
            out.text
        );
    }
    assert!(
        dev.asked().is_empty(),
        "nothing reached the device: {:?}",
        dev.asked()
    );
    for tool in ["corelens_status", "list_devices", "get_topology"] {
        let out = execute(&host, tool, serde_json::json!({})).await;
        assert!(!out.text.contains("read-only"), "{tool}: {}", out.text);
    }
}

/// A model asked anything outside the chat, such as an as-built's
/// summary, is refused while read-only before anything is sent, and the
/// as-built itself is still made.
#[test]
fn a_question_to_a_model_outside_the_chat_is_refused_while_read_only() {
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    state.licence = read_only_licensing();
    let facts = [("ev:example".to_string(), "SW1 has 48 ports.".to_string())];
    let refused = tauri::async_runtime::block_on(crate::ai::grounded::complete(
        &state,
        "p1",
        "asbuilt_summary",
        &facts,
        "Summarise the facts.",
        &[],
    ))
    .unwrap_err();
    assert!(
        refused.contains("read-only") && refused.contains("send a question to the assistant"),
        "{refused}"
    );
}

/// A model's summary of an investigation's incident is refused while
/// read-only before anything is sent; the report itself is still made.
#[test]
fn an_incident_summary_is_refused_while_read_only() {
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    state.licence = read_only_licensing();
    let incident = {
        let conn = state.db.lock().unwrap();
        crate::mcp::investigations::seed_approved(&conn, "p1");
        let row = crate::mcp::audit::Entry {
            at_ms: 1_756_000_000_000,
            project_id: Some("p1".into()),
            tool: "run_show_command".into(),
            device: "SW1".into(),
            command: "show clock".into(),
            outcome: "ok".into(),
            result: "09:00:00 UTC".into(),
            investigation_id: Some(crate::mcp::investigations::TEST_ID.into()),
            ..Default::default()
        };
        crate::mcp::audit::record(&conn, &row).unwrap();
        crate::incident::build(
            &conn,
            "p1",
            crate::mcp::investigations::TEST_ID,
            &Default::default(),
            1_756_000_100_000,
        )
        .unwrap()
    };
    let refused =
        tauri::async_runtime::block_on(crate::incident::summarise(&state, "p1", &incident))
            .unwrap_err();
    assert!(
        refused.contains("read-only") && refused.contains("send a question to the assistant"),
        "{refused}"
    );
    let md = crate::incident::markdown(
        &incident,
        crate::incident::Audience::Customer,
        &Default::default(),
        None,
    )
    .unwrap();
    assert!(md.contains("| SW1 | show clock | answered |"), "{md}");
}

/// A terminal copilot question is refused while read-only, before the
/// session's lines are read.
#[test]
fn a_copilot_question_is_refused_while_read_only() {
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    state.sessions.hold_for_test(
        "p1",
        "ssh-1",
        "192.0.2.10",
        Some(("n1", "SW1", "Cisco · C9300 · IOS-XE")),
        "SW1#show clock\r\n*09:00:00.000 UTC Mon Dec 1 2026\r\nSW1#",
    );
    state.licence = read_only_licensing();
    let attachment = crate::ai::copilot::Attachment {
        session_id: "ssh-1".into(),
        from_line: None,
        to_line: None,
    };
    let refused = crate::ai::ready(&state, "Explain these lines.", Some(&attachment))
        .err()
        .unwrap();
    assert!(
        refused.contains("read-only") && refused.contains("send a question to the assistant"),
        "{refused}"
    );
    let conn = state.db.lock().unwrap();
    assert!(crate::mcp::audit::list(&conn, None, 10)
        .unwrap()
        .iter()
        .all(|e| e.tool != crate::mcp::audit::COPILOT_TOOL));
}

/// An approval is refused where it starts; a denial is still taken.
#[test]
fn approving_a_change_is_refused_while_read_only() {
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let hub = crate::mcp::changes::ChangeHub::default();
    let open =
        crate::mcp::changes::decide_as_operator(&state, &hub, "no-such-change", vec![1], &[], None)
            .unwrap_err();
    assert!(!open.contains("read-only"), "{open}");
    state.licence = read_only_licensing();
    let refused =
        crate::mcp::changes::decide_as_operator(&state, &hub, "no-such-change", vec![1], &[], None)
            .unwrap_err();
    assert!(
        refused.contains("read-only") && refused.contains("apply a change"),
        "{refused}"
    );
}

/// Approving a rollback puts back a change already applied and is never
/// refused for the licence; approving a keep keeps one, and is.
#[test]
fn approving_a_rollback_stays_open_while_read_only_and_a_keep_does_not() {
    use crate::mcp::changes::{rollback, store, ChangeHub, Kind};
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    state.licence = read_only_licensing();
    let hub = ChangeHub::default();
    let project = crate::commands::open_project(&state).expect("a project is open");
    {
        let conn = state.db.lock().unwrap();
        store::put(
            &conn,
            &rollback::fixture(Kind::Rollback, "rb000001", &project),
        )
        .unwrap();
        store::put(&conn, &rollback::fixture(Kind::Keep, "kp000001", &project)).unwrap();
    }
    let rollback = crate::mcp::changes::decide_as_operator(
        &state,
        &hub,
        "rb000001",
        vec![0],
        &["SW1".into()],
        None,
    )
    .unwrap_err();
    assert!(
        !rollback.contains("read-only") && rollback.contains("no longer waiting"),
        "{rollback}"
    );
    let keep = crate::mcp::changes::decide_as_operator(
        &state,
        &hub,
        "kp000001",
        vec![0],
        &["SW1".into()],
        None,
    )
    .unwrap_err();
    assert!(keep.contains("read-only"), "{keep}");
}

/// While the application hands over to an installer nothing is permitted,
/// whatever the licence says, and a save is not let through either; the
/// licence's own state is not touched, and the doors open again as they
/// were when the hand-over does not happen.
#[test]
fn nothing_is_permitted_while_writes_are_stopped() {
    let l = Licensing::permitting();
    assert_permits_all(&l);
    assert_eq!(l.permit(Action::Save), Ok(()));
    assert_eq!(l.writes_stopped(), None);

    assert!(l.stop_writes("going back to version 9.1.0"));
    assert!(!l.stop_writes("doing something else"), "one at a time");
    assert_eq!(
        l.writes_stopped().as_deref(),
        Some("going back to version 9.1.0")
    );
    for a in GATED.iter().chain([Action::Save].iter()) {
        let refused = l.permit(*a).expect_err("refused while stopped");
        assert!(
            refused
                .starts_with("Corelens Desktop AI is going back to version 9.1.0, so it cannot "),
            "{refused}"
        );
        assert!(
            refused.ends_with(" now. Nothing has been removed."),
            "{refused}"
        );
        assert!(!refused.contains("read-only"), "{refused}");
    }
    assert_eq!(
        l.permit(Action::Edit).unwrap_err(),
        "Corelens Desktop AI is going back to version 9.1.0, so it cannot change a project now. Nothing has been removed."
    );
    assert!(!l.view().read_only, "the licence is as it was");

    l.resume_writes();
    assert_eq!(l.writes_stopped(), None);
    assert_permits_all(&l);
    assert_eq!(l.permit(Action::Save), Ok(()));

    // A read-only copy says the same while stopped, and why it is
    // read-only again afterwards.
    let over = Licensing::trial_over();
    assert!(over.stop_writes("going back to version 9.1.0"));
    let refused = over.permit(Action::Save).unwrap_err();
    assert!(refused.contains("going back to version 9.1.0"), "{refused}");
    over.resume_writes();
    assert_read_only(&over);
}

fn body(text: &str, head: &str) -> String {
    let text = crate::source_scan::text(text);
    let from = text
        .find(head)
        .unwrap_or_else(|| panic!("{head} not found"));
    let to = from + text[from..].find("\n}\n").expect("a function's end");
    text[from..to].to_string()
}

/// A Windows checkout may end the source's lines with CR LF: a function's
/// body is found there as it is on any other system.
#[test]
fn a_function_s_body_is_found_in_source_with_cr_lf_line_ends() {
    let lf = "pub fn a() {\n    crate::licence::permit(x);\n}\n\npub fn b() {\n    other();\n}\n";
    let crlf = lf.replace('\n', "\r\n");
    for text in [lf.to_string(), crlf] {
        let a = body(&text, "pub fn a(");
        assert!(a.contains("permit(") && !a.contains("other()"), "{a:?}");
        assert!(body(&text, "pub fn b(").contains("other()"));
    }
}

/// Where each gated action starts in Rust, it asks the licence first; the
/// actions that must always work never do.
#[test]
fn each_action_is_gated_where_it_starts_and_the_rest_never_are() {
    let files = [
        ("collection.rs", include_str!("../collection.rs")),
        ("discovery.rs", include_str!("../discovery.rs")),
        ("meraki.rs", include_str!("../meraki.rs")),
        ("ai/mod.rs", include_str!("../ai/mod.rs")),
        ("diagnose/mod.rs", include_str!("../diagnose/mod.rs")),
        ("mcp/mod.rs", include_str!("../mcp/mod.rs")),
        ("mcp/changes/mod.rs", include_str!("../mcp/changes/mod.rs")),
        (
            "mcp/changes/record.rs",
            include_str!("../mcp/changes/record.rs"),
        ),
        (
            "mcp/changes/decide.rs",
            include_str!("../mcp/changes/decide.rs"),
        ),
        (
            "mcp/changes/model.rs",
            include_str!("../mcp/changes/model.rs"),
        ),
        (
            "mcp/changes/propose.rs",
            include_str!("../mcp/changes/propose.rs"),
        ),
        ("mcp/changes/run.rs", include_str!("../mcp/changes/run.rs")),
        (
            "mcp/changes/save.rs",
            include_str!("../mcp/changes/save.rs"),
        ),
        (
            "mcp/changes/rollback.rs",
            include_str!("../mcp/changes/rollback.rs"),
        ),
        ("commands.rs", include_str!("../commands.rs")),
        ("vault_commands.rs", include_str!("../vault_commands.rs")),
        ("shared.rs", include_str!("../shared.rs")),
        ("timetravel.rs", include_str!("../timetravel.rs")),
        ("cite.rs", include_str!("../cite.rs")),
        ("diagbundle.rs", include_str!("../diagbundle.rs")),
        ("ai/grounded.rs", include_str!("../ai/grounded.rs")),
        ("asbuilt.rs", include_str!("../asbuilt.rs")),
        ("query.rs", include_str!("../query.rs")),
        (
            "endpoint_history.rs",
            include_str!("../endpoint_history.rs"),
        ),
        ("intent.rs", include_str!("../intent.rs")),
        ("whatif.rs", include_str!("../whatif.rs")),
        (
            "workspace_transfer.rs",
            include_str!("../workspace_transfer.rs"),
        ),
        ("mcp/forward.rs", include_str!("../mcp/forward.rs")),
        ("incident.rs", include_str!("../incident.rs")),
        ("migrate.rs", include_str!("../migrate.rs")),
        ("managers.rs", include_str!("../managers.rs")),
        ("terminal.rs", include_str!("../terminal.rs")),
        (
            "mcp/meraki_tools.rs",
            include_str!("../mcp/meraki_tools.rs"),
        ),
        ("library/mod.rs", include_str!("../library/mod.rs")),
        ("connected.rs", include_str!("../connected.rs")),
        ("baselines.rs", include_str!("../baselines.rs")),
        (
            "mcp/changes/api/mod.rs",
            include_str!("../mcp/changes/api/mod.rs"),
        ),
        ("neighbours.rs", include_str!("../neighbours.rs")),
        ("goback.rs", include_str!("../goback.rs")),
        ("live_compare.rs", include_str!("../live_compare.rs")),
    ];
    let src = |name: &str| files.iter().find(|(n, _)| *n == name).unwrap().1;
    for (file, head, action) in [
        (
            "collection.rs",
            "pub async fn start_collection(",
            "Action::Collection",
        ),
        (
            "collection.rs",
            "pub async fn collection_live(",
            "Action::LivePath",
        ),
        ("discovery.rs", "pub async fn start_crawl(", "Action::Crawl"),
        (
            "discovery.rs",
            "pub async fn start_backup(",
            "Action::Backup",
        ),
        (
            "meraki.rs",
            "pub async fn meraki_discover(",
            "Action::Crawl",
        ),
        ("meraki.rs", "pub async fn meraki_backup(", "Action::Backup"),
        // The chat's checks, the licence first, are made in one place
        // before a turn starts or a terminal's lines are read.
        ("ai/mod.rs", "pub(crate) fn ready(", "Action::AiChat"),
        // Every question to a model outside the chat goes through one door.
        ("ai/grounded.rs", "pub async fn complete(", "Action::AiChat"),
        (
            "diagnose/mod.rs",
            "pub async fn diagnose_start(",
            "Action::Diagnose",
        ),
        (
            "diagnose/mod.rs",
            "pub async fn diagnose_propose(",
            "Action::Proposal",
        ),
        (
            "mcp/mod.rs",
            "pub fn investigation_decide(",
            "Action::Investigation",
        ),
        (
            "mcp/mod.rs",
            "pub fn live_session_start(",
            "Action::LiveSession",
        ),
        (
            "mcp/mod.rs",
            "pub(crate) async fn execute_in(",
            "Action::AiTool",
        ),
        (
            "mcp/changes/mod.rs",
            "pub(crate) fn decide_with_request(",
            "Action::Change",
        ),
        // An assistant's draft is offered for the document.
        ("intent.rs", "fn draft(", "Action::AiTool"),
        ("commands.rs", "pub fn save_project(", "Action::Save"),
        (
            "commands.rs",
            "pub async fn test_probe_now(",
            "Action::Check",
        ),
        (
            "commands.rs",
            "pub async fn traceroute_now(",
            "Action::Check",
        ),
        (
            "commands.rs",
            "pub async fn start_validation(",
            "Action::Check",
        ),
        ("commands.rs", "pub async fn start_sweep(", "Action::Sweep"),
        (
            "commands.rs",
            "pub fn pick_export_folder(",
            "Action::Export",
        ),
        ("commands.rs", "pub fn save_export(", "Action::Export"),
        (
            "commands.rs",
            "pub fn save_project_folder(",
            "Action::Export",
        ),
        ("commands.rs", "pub fn save_projects(", "Action::Export"),
        (
            "vault_commands.rs",
            "pub fn export_vault(",
            "Action::Export",
        ),
        (
            "vault_commands.rs",
            "pub fn export_workspace_vault(",
            "Action::Export",
        ),
        (
            "shared.rs",
            "pub async fn link_project_folder(",
            "Action::Edit",
        ),
        (
            "shared.rs",
            "pub async fn adopt_shared_project(",
            "Action::Edit",
        ),
        ("shared.rs", "pub async fn keep_project(", "Action::Save"),
        (
            "workspace_transfer.rs",
            "pub fn place_imported_project(",
            "Action::Edit",
        ),
        ("terminal.rs", "pub async fn ssh_open(", "Action::Connect"),
        (
            "terminal.rs",
            "pub async fn telnet_open(",
            "Action::Connect",
        ),
        (
            "terminal.rs",
            "pub async fn console_open(",
            "Action::Connect",
        ),
        ("terminal.rs", "pub fn ssh_external(", "Action::Connect"),
        (
            "terminal.rs",
            "pub async fn ssh_test_credential(",
            "Action::Connect",
        ),
        (
            "discovery.rs",
            "pub async fn ping_from_device(",
            "Action::Connect",
        ),
        (
            "discovery.rs",
            "pub async fn get_device_info(",
            "Action::Connect",
        ),
        (
            "discovery.rs",
            "pub async fn get_device_links(",
            "Action::Connect",
        ),
        // One device asked now who is on its ports: a login to it.
        (
            "neighbours.rs",
            "pub async fn device_neighbours_live(",
            "Action::Connect",
        ),
        // One capture compared with its device now: a login to it. What
        // it answered is written only when kept, which changes the project.
        (
            "live_compare.rs",
            "pub(crate) async fn compare_in(",
            "Action::Connect",
        ),
        ("live_compare.rs", "pub(crate) fn keep_in(", "Action::Edit"),
        (
            "discovery.rs",
            "pub async fn traceroute_from_device(",
            "Action::Connect",
        ),
        (
            "discovery.rs",
            "pub async fn ecmp_leg_from_device(",
            "Action::Connect",
        ),
        (
            "discovery.rs",
            "pub async fn read_gateway_arp(",
            "Action::Connect",
        ),
        (
            "discovery.rs",
            "pub async fn identify_sweep_hosts(",
            "Action::Sweep",
        ),
        (
            "meraki.rs",
            "pub async fn meraki_health_check(",
            "Action::Check",
        ),
        (
            "connected.rs",
            "pub fn connected_device_note_set(",
            "Action::Edit",
        ),
        (
            "collection.rs",
            "pub async fn import_captures(",
            "Action::Edit",
        ),
        ("baselines.rs", "pub fn save_baseline(", "Action::Edit"),
        ("baselines.rs", "pub fn delete_baseline(", "Action::Edit"),
        ("timetravel.rs", "pub fn run_mark_set(", "Action::Edit"),
        ("commands.rs", "pub fn diagram_pdf(", "Action::Export"),
        ("commands.rs", "pub fn diagram_pdf_pages(", "Action::Export"),
        ("commands.rs", "pub fn diagram_vsdx(", "Action::Export"),
        (
            "commands.rs",
            "pub async fn update_validation(",
            "Action::Check",
        ),
        (
            "diagnose/mod.rs",
            "pub fn diagnose_export_md(",
            "Action::Export",
        ),
        (
            "mcp/changes/mod.rs",
            "pub fn change_export(",
            "Action::Export",
        ),
        (
            "mcp/changes/record.rs",
            "pub fn change_record_export(",
            "Action::Export",
        ),
        (
            "mcp/changes/api/mod.rs",
            "pub fn proposal_download(",
            "Action::Export",
        ),
        (
            "mcp/mod.rs",
            "pub fn mcp_activity_export(",
            "Action::Export",
        ),
        ("mcp/mod.rs", "pub fn audit_export(", "Action::Export"),
        (
            "mcp/mod.rs",
            "pub fn audit_export_workspace(",
            "Action::Export",
        ),
        ("mcp/mod.rs", "pub fn audit_records_csv(", "Action::Export"),
        (
            "vault_commands.rs",
            "pub fn export_credential_use(",
            "Action::Export",
        ),
        ("ai/mod.rs", "pub fn ai_chat_export(", "Action::Export"),
        (
            "connected.rs",
            "pub async fn connected_devices_workbook(",
            "Action::Export",
        ),
        ("incident.rs", "pub fn incident_report(", "Action::Export"),
        (
            "mcp/meraki_tools.rs",
            "pub fn meraki_live_decide(",
            "Action::AiTool",
        ),
        ("library/mod.rs", "pub fn runbook_step_set(", "Action::Edit"),
        (
            "diagnose/mod.rs",
            "pub fn diagnose_pattern_save(",
            "Action::Edit",
        ),
        (
            "diagnose/mod.rs",
            "pub fn diagnose_pattern_delete(",
            "Action::Edit",
        ),
        ("diagnose/mod.rs", "pub fn diagnose_clear(", "Action::Edit"),
        // A model's summary of an investigation, before its record is read.
        (
            "incident.rs",
            "pub async fn incident_summary(",
            "Action::AiChat",
        ),
        // Going back with the copy from before put in the data's place:
        // the working data is replaced.
        (
            "goback.rs",
            "pub async fn go_back(\n    app: AppHandle",
            "Action::RestoreData",
        ),
        // Data set aside asked to take the working data's place at the
        // next start: the working data is replaced then.
        (
            "goback.rs",
            "pub fn set_aside_put_back(",
            "Action::RestoreData",
        ),
    ] {
        let b = body(src(file), head);
        assert!(
            b.contains("crate::licence::permit(") && b.contains(action),
            "{file}: {head} is not gated with {action}"
        );
    }
    let send = body(src("ai/mod.rs"), "pub async fn ai_chat_send(");
    let first = send
        .lines()
        .find(|l| l.contains("ready(") || l.contains("spawn("))
        .unwrap_or_default();
    assert!(
        first.contains("= ready(state.inner()"),
        "ai_chat_send asks ready() before it starts a turn: {first}"
    );
    // Carrying a stopped turn on is a turn like any other.
    let resume = body(src("ai/mod.rs"), "pub async fn ai_chat_resume(");
    let first = resume
        .lines()
        .find(|l| l.contains("ready(") || l.contains("begin(") || l.contains("spawn("))
        .unwrap_or_default();
    assert!(
        first.contains("= ready(state.inner()"),
        "ai_chat_resume asks ready() before it starts a turn: {first}"
    );
    for (file, head) in [
        ("commands.rs", "pub fn list_projects("),
        ("commands.rs", "pub fn load_project("),
        ("commands.rs", "pub fn set_open_project("),
        ("commands.rs", "pub fn get_settings("),
        ("commands.rs", "pub fn set_setting("),
        // A workspace's settings, like this computer's and a project's.
        ("commands.rs", "pub fn get_workspace_settings("),
        ("commands.rs", "pub fn set_workspace_setting("),
        // Where a file goes is asked for the support bundle too; writing
        // an export there is what is refused.
        ("commands.rs", "pub fn pick_export_target("),
        ("commands.rs", "pub fn crawl_run_result("),
        ("vault_commands.rs", "pub fn vault_status("),
        ("vault_commands.rs", "pub fn unlock_vault("),
        ("vault_commands.rs", "pub fn list_credentials("),
        // One workspace's logins, brought in from a file.
        ("vault_commands.rs", "pub fn import_workspace_vault("),
        ("collection.rs", "pub fn collection_run("),
        ("diagnose/mod.rs", "pub fn diagnose_get("),
        ("mcp/changes/mod.rs", "pub fn change_list("),
        // Planning the undoing of a change already on a device puts it
        // back; it is never refused, nor is the check it goes through.
        ("mcp/changes/mod.rs", "pub async fn change_plan_rollback("),
        (
            "mcp/changes/mod.rs",
            "pub(crate) fn plan_rollback_as_operator(",
        ),
        ("ai/mod.rs", "pub fn ai_settings("),
        ("ai/mod.rs", "pub fn ai_setting_set("),
        ("shared.rs", "pub async fn read_kept_project("),
        ("workspace_transfer.rs", "pub fn project_workspace_stamp("),
        // Workspaces arrange projects; they reach no device.
        ("commands.rs", "pub fn list_workspaces("),
        ("commands.rs", "pub fn create_workspace("),
        ("commands.rs", "pub fn rename_workspace("),
        ("commands.rs", "pub fn delete_workspace("),
        ("commands.rs", "pub fn move_project_to_workspace("),
        ("commands.rs", "pub fn log_client_error("),
        // What a page that ended had noted, for the app's log.
        ("commands.rs", "pub fn log_page_note("),
        // The ledger's own checks.
        // The notice naming the workspaces that let assistants in.
        ("mcp/mod.rs", "pub async fn mcp_allowed_notice_dismiss("),
        ("mcp/mod.rs", "pub fn audit_verify("),
        // A checkpoint of what is already recorded, as unlocking makes one.
        ("mcp/mod.rs", "pub fn audit_sign("),
        ("mcp/mod.rs", "pub fn audit_sign_from_here("),
        ("mcp/mod.rs", "pub fn audit_records("),
        // A manager connection tested from Settings: one sign-in the
        // person pressed for, like the other settings never refused.
        ("managers.rs", "pub async fn manager_connection_test("),
        ("diagbundle.rs", "pub fn diagnostic_bundle_preview("),
        ("diagbundle.rs", "pub fn diagnostic_bundle_save("),
        // The crash report offered at a start and the problem report read
        // and write files on this computer only.
        ("diagbundle.rs", "pub fn crash_report_pending("),
        ("diagbundle.rs", "pub fn crash_report_preview("),
        ("diagbundle.rs", "pub fn crash_report_delete("),
        ("diagbundle.rs", "pub fn crash_report_dismiss("),
        ("diagbundle.rs", "pub fn problem_report_preview("),
        ("diagbundle.rs", "pub fn text_report_save("),
        ("diagbundle.rs", "pub fn open_log_folder("),
        // A run's history and what-if over it read what a run
        // already holds.
        ("timetravel.rs", "pub async fn run_timeline("),
        ("timetravel.rs", "pub async fn run_diff("),
        ("timetravel.rs", "pub async fn what_changed("),
        ("collection.rs", "pub fn collection_path("),
        ("cite.rs", "pub fn cite_resolve("),
        // A run's as-built is laid out from what the run already holds.
        ("asbuilt.rs", "pub fn asbuilt_data("),
        // A question asked of a run reads what the run already holds.
        ("query.rs", "pub fn query_run("),
        // A device's neighbours as a kept run holds them: no device is asked.
        ("neighbours.rs", "pub fn device_neighbours("),
        // Letting go of an answer held in memory writes and asks nothing.
        ("live_compare.rs", "pub fn discard_live_capture("),
        // Endpoint history reads what the kept runs already hold.
        ("endpoint_history.rs", "pub fn endpoint_history("),
        ("endpoint_history.rs", "pub fn unused_ports("),
        ("query.rs", "pub(crate) fn ask_tool("),
        // Intent checks judge what a run already holds; a draft is only
        // dropped here, never written.
        ("intent.rs", "pub fn intent_evaluate("),
        ("intent.rs", "pub fn intent_drafts("),
        ("intent.rs", "pub fn intent_draft_discard("),
        // A failure, or a proposed change, modelled over a run reads what
        // the run already holds; the change is applied to the model only.
        ("whatif.rs", "pub fn whatif_failure("),
        ("whatif.rs", "pub fn whatif_change("),
        ("whatif.rs", "pub(crate) fn what_if_tool("),
        // Forwarding the ledger to the person's syslog server copies records
        // already kept, as an export does: no collection, device, AI
        // provider or change is involved.
        ("mcp/forward.rs", "pub fn forward_status("),
        ("mcp/forward.rs", "pub fn forward_set("),
        ("mcp/forward.rs", "pub fn set("),
        ("mcp/forward.rs", "pub fn pump("),
        ("incident.rs", "pub(crate) fn report_tool("),
        // A translation reads what a run already holds, and writes only
        // text for the engineer to review: nothing is sent to a device.
        ("migrate.rs", "pub fn migrate_sources("),
        ("migrate.rs", "pub fn migrate_translate("),
        ("migrate.rs", "pub(crate) fn report_tool("),
        // Which version came before, and what is kept on this computer
        // for going back to it: asked, listed and deleted like a setting.
        // Going back itself is refused only where it replaces the data.
        ("goback.rs", "pub async fn previous_version_check("),
        ("goback.rs", "pub fn kept_data("),
        ("goback.rs", "pub fn kept_copy_delete("),
        ("goback.rs", "pub fn set_aside_delete("),
        // Calling a going-back off, calling off a putting-back that was
        // asked for, and marking a start's note as read change no data.
        ("goback.rs", "pub fn go_back_cancel("),
        ("goback.rs", "pub fn set_aside_put_back_cancel("),
        ("goback.rs", "pub fn kept_note_read("),
    ] {
        let text = src(file);
        let Some(at) = text.find(head) else {
            panic!("{file}: {head} not found")
        };
        let b = body(&text[at..], head);
        assert!(
            !b.contains("licence::"),
            "{file}: {head} must never be refused for the licence"
        );
    }
    // The licence's own commands are never gated.
    let own = include_str!("mod.rs");
    assert!(!body(own, "pub fn licence_status(").contains("permit("));
    assert!(!body(own, "pub fn licence_load(").contains("permit("));
    assert!(!body(own, "pub fn licence_save_request(").contains("permit("));
}

/// Copied from Settings to be sent to the supplier, the request code is not
/// taken for a service's key where one is pasted next; a key of the same
/// letters is still a key.
#[test]
fn the_request_code_is_refused_where_a_key_is_pasted() {
    let code = MachineCode::from_os_id("00000000-fixture-machine").to_string();
    for which in ["anthropic", "openai", "snowflake", "local"] {
        let why = crate::ai::keys::check(which, &code).unwrap_err();
        assert!(why.contains("licence request code"), "{which}: {why}");
    }
    let bare: String = code.chars().filter(|c| *c != '-').collect();
    for key in [
        bare.as_str(),
        "fixture-client-id-0000",
        "ABCDE-FGHJK-MNPQR-STVWX-YZ012-34",
    ] {
        assert!(not_our_request_code(key).is_ok(), "{key}");
    }
}

/// A live path check logs into every device on the path: while read-only
/// it is refused before a saved login is read or anything is dialled, and
/// the refusal says what was refused.
#[test]
fn a_live_path_check_is_refused_before_any_login_while_read_only() {
    let l = read_only_licensing();
    let refused = l.permit(Action::LivePath).unwrap_err();
    assert!(
        refused.contains("read-only") && refused.contains("check a path live"),
        "{refused}"
    );
    let b = body(
        include_str!("../collection.rs"),
        "pub async fn collection_live(",
    );
    let gate = b.find("crate::licence::permit(").expect("gated");
    for after in [
        "limiter.allow(",
        "ssh_credentials(",
        "note_use(",
        "path_model(",
    ] {
        let at = b
            .find(after)
            .unwrap_or_else(|| panic!("{after} not found in collection_live"));
        assert!(gate < at, "the licence is asked before {after}");
    }
}

/// A capture compared with its device is a login to the device: while
/// read-only it is refused before the capture is read, a login is opened
/// or anything is dialled, and an answer held from before is not written.
#[tokio::test]
async fn comparing_a_capture_with_its_device_is_refused_while_read_only() {
    use crate::live_compare::{compare_in, keep_in, CompareLiveInput, Held};
    use crate::mcp::fake_device::FakeDevice;
    let dev = FakeDevice::start().await;
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let root = tempfile::tempdir().unwrap();
    crate::db::set_project_setting(
        &state.db.lock().unwrap(),
        "p1",
        "backupFolder",
        Some(root.path().to_str().unwrap()),
    )
    .unwrap();
    let file = "20260101-000000-running-config-SW1-127.0.0.1-2026-01-01.txt";
    std::fs::create_dir_all(root.path().join("SW1")).unwrap();
    std::fs::write(
        root.path().join("SW1").join(file),
        "version 15.2\n!\nhostname SW1\n!\ninterface Gi0/1\n!\nend\n",
    )
    .unwrap();
    let ask = || {
        let input: CompareLiveInput = serde_json::from_value(serde_json::json!({
            "device": "SW1", "filename": file, "address": "127.0.0.1",
            "credentialId": "cred-1", "port": dev.port,
        }))
        .unwrap();
        let typed: crate::discovery::CredentialInput =
            serde_json::from_value(serde_json::json!({ "username": "", "password": "" })).unwrap();
        (input, typed)
    };
    let held = Held::new();

    // Licensed: the device is asked, and its answer is held.
    let (input, typed) = ask();
    let answered = compare_in(
        &state,
        &held,
        input,
        typed,
        "20260102-000000".into(),
        "p1".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("a licensed copy compares: {e}"));
    let dialled = dev.connections();
    assert!(dialled > 0);

    state.licence = read_only_licensing();
    let (input, typed) = ask();
    let refused = compare_in(
        &state,
        &held,
        input,
        typed,
        "20260102-000100".into(),
        "p1".into(),
    )
    .await
    .err()
    .expect("refused while read-only");
    assert!(
        refused.contains("read-only") && refused.contains("connect to a device"),
        "{refused}"
    );
    assert_eq!(dev.connections(), dialled, "a refused comparison dialled");
    // What was held before the licence ended is not written either.
    let refused = keep_in(&state, &held, &answered.id, "p1").unwrap_err();
    assert!(refused.contains("read-only"), "{refused}");
    let files: Vec<_> = std::fs::read_dir(root.path().join("SW1"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(files.len(), 1, "a capture was written while read-only");
}

// ---------------------------------------------------------------- one computer

#[test]
fn a_licence_holds_on_the_computer_it_was_issued_for() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2027-12-31"));
    let l = rig.start();
    let v = l.view();
    assert_eq!(v.state, Standing::Licensed);
    assert_eq!(
        v.request_code.as_deref(),
        Some(MachineCode::from_os_id(HERE_ID).to_string().as_str())
    );
    assert_eq!(
        (
            v.problem.as_deref(),
            v.problem_kind,
            v.machine_problem.as_deref()
        ),
        (None, None, None)
    );
    assert_permits_all(&l);
}

#[test]
fn a_licence_for_another_computer_is_refused_and_says_so() {
    let rig = Rig::new();
    rig.start();
    // During the trial: it is not used, the trial goes on, and the reason is shown.
    rig.put_licence(&rig.signed_elsewhere("2027-12-31"));
    let v = rig.start().view();
    assert_eq!(v.state, Standing::Trial, "{v:?}");
    assert_eq!(v.problem_kind, Some("otherComputer"));
    assert!(
        v.problem
            .as_deref()
            .is_some_and(|p| p.contains("issued for another computer")),
        "{v:?}"
    );
    assert!(
        v.customer.is_none(),
        "another computer's licence is not shown as this one's"
    );
    // After the trial: read-only.
    rig.set_now(T0 + 20 * DAY);
    let l = rig.start();
    assert_eq!(l.view().state, Standing::TrialOver);
    assert_read_only(&l);

    // Loading one is refused with the reason, and the file is not kept.
    std::fs::remove_file(rig.dir.path().join(LICENCE_FILE)).unwrap();
    let refused = l
        .install(&rig.db, &rig.signed_elsewhere("2027-12-31"))
        .unwrap_err();
    assert_eq!(refused.kind, "otherComputer");
    assert!(refused.message.contains("Settings → Licence"), "{refused}");
    assert!(!rig.dir.path().join(LICENCE_FILE).exists());
    // Another computer is said even of one that has also expired.
    assert_eq!(
        l.install(&rig.db, &rig.signed_elsewhere("2026-12-05"))
            .unwrap_err()
            .kind,
        "otherComputer"
    );
    assert_read_only(&l);
}

#[test]
fn a_licence_of_the_first_format_is_refused_as_tied_to_no_computer() {
    let rig = Rig::new();
    let l = rig.start();
    // As the first format's issuing tool wrote it, signed by the right key.
    let v1 = serde_json::json!({
        "version": 1, "id": "LIC-TEST-1", "customer": "Example Co", "seats": 5,
        "issued": "2026-01-01", "expiry": "2027-12-31", "features": ["ai"],
    });
    use base64::Engine as _;
    use corelens_licence::ed25519_dalek::Signer as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let payload = serde_json::to_vec(&v1).unwrap();
    let file = serde_json::json!({
        "format": "corelens-licence", "payload": b64.encode(&payload), "signature": b64.encode(rig.key.sign(&payload).to_bytes()),
    })
    .to_string();
    let refused = l.install(&rig.db, &file).unwrap_err();
    assert_eq!(refused.kind, "unbound");
    assert!(
        refused.message.contains("not tied to a computer"),
        "{refused}"
    );
    rig.put_licence(&file);
    let v = rig.start().view();
    assert_eq!(
        (v.state, v.problem_kind),
        (Standing::Trial, Some("unbound")),
        "{v:?}"
    );
}

#[test]
fn without_this_computers_identifier_there_is_no_request_and_no_licence() {
    let rig = Rig::new();
    rig.set_machine(Err(
        "/etc/machine-id cannot be read (No such file or directory)",
    ));
    rig.put_licence(&rig.signed("2027-12-31"));
    let l = rig.start();
    let v = l.view();
    // The trial is unaffected; the licence cannot be checked against this computer.
    assert_eq!(v.state, Standing::Trial, "{v:?}");
    assert_eq!(v.request_code, None);
    let why = v.machine_problem.clone().unwrap();
    assert!(
        why.contains("could not read this computer's identifier")
            && why.contains("/etc/machine-id"),
        "{why}"
    );
    // The reason is a sentence of its own, so one that says how to make an
    // identifier reads as advice and not as an aside.
    assert!(
        why.ends_with(
            "against this computer. /etc/machine-id cannot be read (No such file or directory)."
        ),
        "{why}"
    );
    assert_eq!(v.problem_kind, Some("noMachine"));
    // No request can be made, and the reason says why in plain words.
    let r = l.request_text("2.24.0", Some("Ali's laptop")).unwrap_err();
    assert!(r.contains("cannot make a request code"), "{r}");
    // A licence is not loaded either, but a forged one is still called forged.
    assert_eq!(
        l.install(&rig.db, &rig.signed("2027-12-31"))
            .unwrap_err()
            .kind,
        "noMachine"
    );
    let forged = corelens_licence::sign(&licence("2027-12-31"), &random_key()).unwrap();
    assert_eq!(l.install(&rig.db, &forged).unwrap_err().kind, "signature");
    // Readable again: the same licence holds.
    rig.set_machine(Ok(HERE_ID));
    assert_eq!(rig.start().view().state, Standing::Licensed);
}

#[test]
fn a_request_file_names_this_computers_code_the_version_the_date_and_the_label() {
    let rig = Rig::new();
    let l = rig.start();
    let text = l.request_text("2.24.0", Some(" Ali's laptop ")).unwrap();
    let r = corelens_licence::Request::parse(&text).unwrap();
    assert_eq!(r.machine().unwrap(), MachineCode::from_os_id(HERE_ID));
    assert_eq!(r.code, l.view().request_code.unwrap());
    assert_eq!(r.version, "2.24.0");
    assert_eq!(r.date.to_string(), "2026-12-04");
    assert_eq!(r.label.as_deref(), Some("Ali's laptop"));
    // The identifier itself is never in it.
    assert!(!text.to_lowercase().contains(HERE_ID));
    assert!(l
        .request_text("2.24.0", Some(&"x".repeat(200)))
        .unwrap_err()
        .contains("longer than"));
}

/// A licence file swapped while running for one issued to another computer,
/// or the data folder taken to another computer: refused at the next check.
#[test]
fn the_periodic_check_reads_the_licence_and_the_computer_again() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2027-12-31"));
    rig.start();
    rig.set_now(T0 + 30 * DAY);
    let l = rig.start();
    assert_permits_all(&l);

    rig.put_licence(&rig.signed_elsewhere("2027-12-31"));
    rig.set_now(T0 + 30 * DAY + 60);
    assert!(!l.due_at(rig.mono + Duration::from_secs(60)));
    assert_permits_all(&l);
    let hour = rig.mono + Duration::from_secs(3_600);
    rig.set_now(T0 + 30 * DAY + 3_600);
    assert!(l.due_at(hour));
    l.check_at(&rig.db, false, hour);
    let v = l.view();
    assert_eq!(
        (v.state, v.problem_kind),
        (Standing::TrialOver, Some("otherComputer")),
        "{v:?}"
    );
    assert_read_only(&l);

    // The right licence back: licensed at the next check.
    rig.put_licence(&rig.signed("2027-12-31"));
    let two = rig.mono + Duration::from_secs(7_200);
    rig.set_now(T0 + 30 * DAY + 7_200);
    l.check_at(&rig.db, false, two);
    assert_permits_all(&l);

    // The same file, but the computer now reads as another one.
    rig.set_machine(Ok(ELSEWHERE_ID));
    let three = rig.mono + Duration::from_secs(10_800);
    rig.set_now(T0 + 30 * DAY + 10_800);
    l.check_at(&rig.db, false, three);
    let v = l.view();
    assert_eq!(
        (v.state, v.problem_kind),
        (Standing::TrialOver, Some("otherComputer")),
        "{v:?}"
    );
    assert_eq!(
        v.request_code.as_deref(),
        Some(MachineCode::from_os_id(ELSEWHERE_ID).to_string().as_str())
    );
    assert_read_only(&l);
}

/// Forwarding the ledger to the person's own syslog server is not refused
/// while read-only: it copies records already kept, as an export does, and
/// reaches no device, AI provider or change.
#[test]
fn forwarding_the_ledger_stays_open_while_read_only() {
    use std::io::Read;
    let mut state = crate::mcp::roundtrip::app_state_as("SW1", true);
    state.licence = read_only_licensing();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let on = crate::mcp::forward::set(
        &state,
        "p1",
        true,
        Some("127.0.0.1"),
        Some(port),
        Some("tcp"),
        None,
    )
    .unwrap();
    assert!(on.enabled, "{on:?}");
    let mut links = crate::mcp::forward::Links::default();
    assert_eq!(
        crate::mcp::forward::pump(&state, "p1", &mut links).unwrap(),
        1,
        "the record of turning it on is sent"
    );
    let (mut got, _) = listener.accept().unwrap();
    got.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut buf = vec![0u8; 4096];
    let n = got.read(&mut buf).unwrap();
    let text = String::from_utf8_lossy(&buf[..n]);
    assert!(text.contains(crate::mcp::forward::ON_KIND), "{text}");
}

/// The work under way when the trial ends can still be saved for a moment;
/// nothing else can be started, and a copy that starts read-only saves
/// nothing.
#[test]
fn unsaved_work_can_be_saved_for_a_moment_after_the_trial_ends() {
    let rig = Rig::new();
    let l = rig.start();
    let t = Instant::now();
    assert!(l.permit_at(Action::Save, t).is_ok());
    rig.set_now(T0 + 30 * DAY);
    let end = t + Duration::from_secs(30 * DAY as u64);
    l.check_at(&rig.db, false, end);
    assert!(l.view().read_only);
    let within = end + Duration::from_secs(super::SAVE_GRACE_SECS - 1);
    assert!(l.permit_at(Action::Save, within).is_ok());
    for a in [
        Action::Edit,
        Action::Check,
        Action::Sweep,
        Action::Connect,
        Action::Export,
    ] {
        assert!(l.permit_at(a, end).is_err(), "{a:?}");
    }
    // A later check does not start the moment again.
    l.check_at(&rig.db, false, end + Duration::from_secs(60));
    let after = end + Duration::from_secs(super::SAVE_GRACE_SECS);
    let refused = l.permit_at(Action::Save, after).unwrap_err();
    assert!(
        refused.contains("read-only") && refused.contains("save a project"),
        "{refused}"
    );
    let again = rig.start();
    assert!(again.view().read_only);
    assert!(again.permit(Action::Save).is_err());
}

/// A licence that cannot be read for a moment while the app runs is read
/// again before anything stops; one that stays unreadable, or is gone, is
/// not held on to, nor is one past its expiry.
#[test]
fn one_failed_read_does_not_end_a_licensed_run() {
    let rig = Rig::new();
    rig.put_licence(&rig.signed("2027-12-31"));
    rig.start();
    rig.set_now(T0 + 60 * DAY);
    let l = rig.start();
    assert_permits_all(&l);
    rig.set_machine(Err("not now"));
    for _ in 0..super::UNREAD_CHECKS {
        l.check_at(&rig.db, false, rig.mono);
        assert_permits_all(&l);
        assert!(l.due_at(rig.mono), "it is read again soon");
    }
    l.check_at(&rig.db, false, rig.mono);
    assert_read_only(&l);
    // Read again, it works again.
    rig.set_machine(Ok(HERE_ID));
    l.check_at(&rig.db, false, rig.mono);
    assert_permits_all(&l);
    // Taken away is not unreadable.
    std::fs::remove_file(rig.dir.path().join(LICENCE_FILE)).unwrap();
    l.check_at(&rig.db, false, rig.mono);
    assert_read_only(&l);
}
