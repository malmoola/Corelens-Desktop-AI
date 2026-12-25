//! The trial's markers: when this install first started, and the latest time
//! it has seen, kept in several places at once and each sealed with an
//! integrity tag.
//!
//! A marker is one line, `corelens-trial-v1;<install>;<first>;<latest>;<tag>`:
//! the install's random id, the first start and the latest time seen (Unix
//! seconds), and an HMAC-SHA256 over the place's name and those fields with a
//! key derived from a constant built into the program and the install id.
//! A marker whose tag does not match was changed by hand and is not believed.
//!
//! The places are the database (table `licence_marker`), a file in the data
//! folder and, where the system has one, the keychain. The earliest valid
//! first start wins and the latest valid time seen wins, so a marker deleted,
//! replaced with one from a fresh install, or changed by hand never makes the
//! trial longer. When every marker present is damaged and none is valid, the
//! trial counts as over rather than starting again.
//!
//! What this cannot do, said plainly: the key is derived from a constant in
//! the program, so a person who reads the binary can make markers of their
//! own, and a person who deletes every place at once (the data folder, its
//! database and the keychain entry) while the application is closed starts
//! a new trial. While it runs, what the last check found is held in memory
//! and counts as one more place. The first check of a run takes the
//! system's clock as it finds it, so a clock far ahead at that moment is
//! kept as the latest time seen; later checks of the run move that time on
//! only as far as the monotonic clock vouches for. The markers make
//! resetting the trial deliberate work; they do not make it impossible.

use hmac::{Hmac, Mac};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

/// The first field of every marker.
const PREFIX: &str = "corelens-trial-v1";

/// Mixed into every marker's key. Not a secret from anyone who reads the
/// program; it only makes a marker written by hand fail its tag.
const EMBEDDED: &str = "d8bb13b43662093a9812c9d469676631c17b9a12ea79560e08cc6a6cb88822cd";

/// The file in the data folder that holds one of the markers.
pub const FILE: &str = "trial.marker";
/// The keychain account that holds another.
pub const KEYCHAIN_ACCOUNT: &str = "trial-marker";

/// The two times a marker keeps, in Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker {
    pub first: i64,
    pub latest: i64,
}

fn key(install: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"corelens-desktop-ai trial marker key\0");
    h.update(EMBEDDED.as_bytes());
    h.update(b"\0");
    h.update(install.as_bytes());
    h.finalize().into()
}

fn mac(place: &str, install: &str, m: Marker) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key(install))
        .expect("HMAC takes a key of any length");
    mac.update(format!("{PREFIX}|{place}|{install}|{}|{}", m.first, m.latest).as_bytes());
    mac
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// An install id: 32 lower-case hex digits.
fn is_install_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// A new random install id.
pub fn new_install_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The marker's text for `place`.
pub fn seal(place: &str, install: &str, m: Marker) -> String {
    let tag = hex(&mac(place, install, m).finalize().into_bytes());
    format!("{PREFIX};{install};{};{};{tag}", m.first, m.latest)
}

/// The install id and times of a marker written for `place`, or `None`
/// when it is not one: a field changed, a tag that does not match, or times
/// that make no sense.
pub fn open(place: &str, text: &str) -> Option<(String, Marker)> {
    let parts: Vec<&str> = text.trim().split(';').collect();
    let [prefix, install, first, latest, tag] = parts.as_slice() else {
        return None;
    };
    if *prefix != PREFIX || !is_install_id(install) {
        return None;
    }
    let m = Marker {
        first: first.parse().ok()?,
        latest: latest.parse().ok()?,
    };
    if m.first < 0 || m.latest < m.first {
        return None;
    }
    let tag = unhex(tag)?;
    mac(place, install, m).verify_slice(&tag).ok()?;
    Some((install.to_string(), m))
}

/// What reading one place found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// Nothing there.
    Missing,
    Present(String),
    /// The place could not be asked (no keychain on this system, or it is
    /// locked). Neither evidence of a first start nor of tampering.
    Unavailable,
}

/// One of the places a marker is kept.
pub trait Place {
    fn name(&self) -> &'static str;
    fn read(&self) -> Read;
    fn write(&self, text: &str) -> Result<(), String>;
}

/// The marker a database is to hold after an earlier copy of it has taken
/// its place: `before` is the marker the database held until then,
/// `restored` the one the copy brought. Neither time goes back: the first
/// start is the earlier of the two and the latest time seen the later, as
/// [`reconcile`] reads several places. A marker that was damaged stays as
/// it was, so putting a copy back is no way to clear it. `None` when
/// neither held one.
pub fn never_back(before: Option<&str>, restored: Option<&str>) -> Option<String> {
    let place = "database";
    let Some(before) = before else {
        return restored.map(str::to_string);
    };
    let Some((install, was)) = open(place, before) else {
        // Damaged: what the next check finds is what it would have found.
        return Some(before.to_string());
    };
    let Some((old_install, old)) = restored.and_then(|text| open(place, text)) else {
        return Some(before.to_string());
    };
    // The install is the one whose first start is the earlier, as in
    // `reconcile`; the marker before wins a tie.
    let install = if old.first < was.first {
        old_install
    } else {
        install
    };
    Some(seal(
        place,
        &install,
        Marker {
            first: was.first.min(old.first),
            latest: was.latest.max(old.latest),
        },
    ))
}

/// The database's marker: one row of `licence_marker`.
pub struct DbPlace<'a>(pub &'a Connection);

/// The table the database's marker lives in.
pub fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS licence_marker (place TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )
}

impl Place for DbPlace<'_> {
    fn name(&self) -> &'static str {
        "database"
    }
    fn read(&self) -> Read {
        match self
            .0
            .query_row(
                "SELECT value FROM licence_marker WHERE place = 'trial'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            Ok(Some(v)) => Read::Present(v),
            Ok(None) => Read::Missing,
            // A table that is gone was removed: nothing there.
            Err(_) => Read::Missing,
        }
    }
    fn write(&self, text: &str) -> Result<(), String> {
        table(self.0).map_err(|e| e.to_string())?;
        self.0
            .execute(
                "INSERT INTO licence_marker (place, value) VALUES ('trial', ?1) ON CONFLICT(place) DO UPDATE SET value = excluded.value",
                params![text],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// The data folder's marker file.
pub struct FilePlace(pub std::path::PathBuf);

impl Place for FilePlace {
    fn name(&self) -> &'static str {
        "file"
    }
    fn read(&self) -> Read {
        match std::fs::read(&self.0) {
            Ok(bytes) if bytes.len() <= 4096 => {
                Read::Present(String::from_utf8_lossy(&bytes).trim().to_string())
            }
            // Something far larger than a marker is not one.
            Ok(_) => Read::Present(String::new()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Read::Missing,
            Err(_) => Read::Unavailable,
        }
    }
    fn write(&self, text: &str) -> Result<(), String> {
        let tmp = self.0.with_extension("marker.tmp");
        std::fs::write(&tmp, format!("{text}\n")).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.0).map_err(|e| e.to_string())
    }
}

/// The keychain's marker, where the system has a keychain.
pub struct KeychainPlace<'a>(pub &'a keyring::Entry);

impl Place for KeychainPlace<'_> {
    fn name(&self) -> &'static str {
        "keychain"
    }
    fn read(&self) -> Read {
        match self.0.get_password() {
            Ok(v) => Read::Present(v),
            Err(keyring::Error::NoEntry) => Read::Missing,
            Err(_) => Read::Unavailable,
        }
    }
    fn write(&self, text: &str) -> Result<(), String> {
        self.0.set_password(text).map_err(|e| e.to_string())
    }
}

/// The trial's clock as the markers tell it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrialClock {
    /// The first start, the earliest any valid marker records.
    pub first: i64,
    /// The time to judge by: this computer's clock, or, when the clock has
    /// gone back by more than a day, the latest time seen plus the time this
    /// run has counted since.
    pub now: i64,
    /// The clock is more than a day behind a time already seen.
    pub rolled_back: bool,
    /// A marker was present and not valid.
    pub tampered: bool,
}

/// How far the clock may go back before the latest time seen is used
/// instead: a time-zone or a clock correction moves it by less.
pub const ROLLBACK_TOLERANCE: i64 = 86_400;

/// How far the wall clock may run ahead of the monotonic one between two
/// checks of one run before the difference is not believed.
pub const DRIFT_TOLERANCE: i64 = 120;

/// What the previous check of this run worked out, held in memory, and the
/// seconds the monotonic clock has counted since. It is a place of its own
/// that cannot be deleted while the application runs, and it is what lets
/// running time count while the wall clock is behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub install: String,
    pub marker: Marker,
    pub elapsed: i64,
}

/// What [`reconcile`] worked out: the clock to judge by, and the install
/// and marker now kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciled {
    pub clock: TrialClock,
    pub install: String,
    pub kept: Marker,
}

/// Reads every place, works out the trial's clock, and writes the
/// reconciled marker back to each place that is reachable and does not
/// already hold it. `trial_secs` is the trial's length: a set of markers
/// that are all damaged is a trial already over. `held` is the previous
/// check of this run, when there was one.
///
/// Within a run, the monotonic clock vouches for how much time has passed:
/// while the wall clock is behind, the time judged by moves on by that much,
/// so setting the clock back does not stop the trial or a licence's expiry;
/// and the latest time seen moves on by no more than that much, so a clock
/// that jumps ahead for a while and is put right leaves nothing behind. The
/// first check of a run has nothing to compare with and takes the clock as
/// it is.
pub fn reconcile(
    places: &[&dyn Place],
    clock_now: i64,
    trial_secs: i64,
    held: Option<&Held>,
) -> Reconciled {
    let reads: Vec<Read> = places.iter().map(|p| p.read()).collect();
    let mut valid: Vec<(String, Marker)> = Vec::new();
    let mut tampered = false;
    for (place, read) in places.iter().zip(&reads) {
        if let Read::Present(text) = read {
            match open(place.name(), text) {
                Some(found) => valid.push(found),
                None => tampered = true,
            }
        }
    }
    // What this run already knows counts as much as any place: deleting
    // every place while the application runs does not start a new trial.
    valid.extend(held.map(|h| (h.install.clone(), h.marker)));
    let (install, first, latest) = match valid.iter().min_by_key(|(_, m)| m.first) {
        Some((install, m)) => (
            install.clone(),
            m.first,
            valid
                .iter()
                .map(|(_, m)| m.latest)
                .max()
                .unwrap_or(m.latest),
        ),
        // Damaged and nothing valid beside it: not a fresh start.
        None if tampered => (new_install_id(), clock_now - trial_secs, clock_now),
        None => (new_install_id(), clock_now, clock_now),
    };
    let rolled_back = latest - clock_now > ROLLBACK_TOLERANCE;
    // `now` is the time judged by, `seen` the latest time seen from here on.
    let (now, seen) = match held {
        Some(h) => {
            let since = h.marker.latest + h.elapsed.max(0);
            if rolled_back {
                let now = latest.max(since);
                (now, now)
            } else {
                (
                    clock_now,
                    latest.max(clock_now.min(since + DRIFT_TOLERANCE)),
                )
            }
        }
        None if rolled_back => (latest, latest),
        None => (clock_now, latest.max(clock_now)),
    };
    let kept = Marker {
        first: first.min(now),
        latest: seen,
    };
    for (place, read) in places.iter().zip(&reads) {
        if *read == Read::Unavailable {
            continue;
        }
        let text = seal(place.name(), &install, kept);
        if *read != Read::Present(text.clone()) {
            if let Err(e) = place.write(&text) {
                crate::applog::warn(
                    "licence",
                    &format!(
                        "the trial marker in the {} could not be written: {e}",
                        place.name()
                    ),
                );
            }
        }
    }
    Reconciled {
        clock: TrialClock {
            first: kept.first,
            now,
            rolled_back,
            tampered,
        },
        install,
        kept,
    }
}
