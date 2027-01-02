//! What was met for the first time and waits for the person before a login
//! is sent: the certificates of device APIs (and of an on-premises FMC a
//! collection or a change goes through), the SSH host keys of machines a
//! Windows login would go to, and those of devices an assistant would sign
//! in to.
//!
//! A device's API is sent a login only once its certificate is approved.
//! Where one is met that nobody has approved, the handshake fails, nothing
//! is sent, and what the certificate says is kept here, per project. The
//! window shows it; approving keeps its fingerprint among the project's host
//! keys, where the next collection or change finds it. Only the window can
//! approve: no tool an assistant is given reaches this.

use corelens_collect::api::conntest::CertInfo;
use corelens_collect::api::AwaitsApproval;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::State;

use crate::commands::{open_project, AppState};
use crate::discovery::NO_PROJECT_OPEN;

type CmdResult<T> = Result<T, String>;

/// What a Windows server's approval is kept under in the project's host keys.
pub(crate) const WINDOWS_PREFIX: &str = "windows:";
/// What the certificate of a Windows server's WinRM is kept under there.
pub(crate) const WINRM_PREFIX: &str = "winrm:";
const TLS_PREFIX: &str = "tls:";

/// The most that wait in one project: the oldest go first. A run through a
/// whole estate fits; a page of them nobody could read does not.
const MOST: i64 = 500;

/// One certificate that waits, as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingCertificate {
    /// `api`, a certificate; `winrm`, that of a Windows server's WinRM;
    /// `windows`, the SSH host key of a Windows server; or `ssh`, that of
    /// a device.
    pub kind: &'static str,
    /// The address whose API showed it.
    pub host: String,
    pub port: u16,
    pub certificate: CertInfo,
}

fn db_err(e: impl std::fmt::Display) -> String {
    format!("database error: {e}")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The table. Made where it is first used, so a database of any version has it.
fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS api_certificates_waiting (
            project_id TEXT NOT NULL,
            host_id TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            subject TEXT NOT NULL,
            issuer TEXT NOT NULL,
            valid_from TEXT NOT NULL,
            valid_until TEXT NOT NULL,
            expired INTEGER NOT NULL,
            seen_ms INTEGER NOT NULL,
            PRIMARY KEY (project_id, host_id)
        );",
    )
}

/// A deleted project's go with it.
pub fn forget_project(conn: &Connection, project: &str) -> rusqlite::Result<()> {
    table(conn)?;
    conn.execute(
        "DELETE FROM api_certificates_waiting WHERE project_id = ?1",
        params![project],
    )?;
    Ok(())
}

/// Keeps a certificate for the person to look at, in the project whose work
/// met it, which need not be the one open by then.
pub fn wait_for(state: &AppState, project: &str, waiting: &AwaitsApproval) {
    let Ok(conn) = state.db.lock() else { return };
    // A project deleted while its job ran keeps nothing.
    if crate::db::project_exists(&conn, project).unwrap_or(false) {
        let _ = keep(&conn, project, waiting);
    }
}

/// Keeps a Windows server's SSH host key for the person to look at.
pub(crate) fn wait_for_server(
    state: &AppState,
    project: &str,
    address: &str,
    port: u16,
    key: &str,
) {
    wait_for(
        state,
        project,
        &AwaitsApproval {
            host: format!("{WINDOWS_PREFIX}{address}"),
            port,
            certificate: CertInfo {
                fingerprint: key.to_string(),
                ..CertInfo::default()
            },
        },
    );
}

/// Keeps the certificate (DER) a Windows server's WinRM showed for the
/// person to look at.
pub(crate) fn wait_for_winrm(
    state: &AppState,
    project: &str,
    address: &str,
    port: u16,
    certificate: &[u8],
) {
    wait_for(
        state,
        project,
        &AwaitsApproval {
            host: format!("{WINRM_PREFIX}{address}"),
            port,
            certificate: corelens_collect::api::conntest::cert_info(certificate),
        },
    );
}

/// Keeps the SSH host key of a device for the person to look at.
pub(crate) fn wait_for_device(
    state: &AppState,
    project: &str,
    address: &str,
    port: u16,
    key: &str,
) {
    wait_for(
        state,
        project,
        &AwaitsApproval {
            host: address.to_string(),
            port,
            certificate: CertInfo {
                fingerprint: key.to_string(),
                ..CertInfo::default()
            },
        },
    );
}

fn keep(conn: &Connection, project: &str, w: &AwaitsApproval) -> rusqlite::Result<()> {
    table(conn)?;
    let c = &w.certificate;
    conn.execute(
        "INSERT OR REPLACE INTO api_certificates_waiting
            (project_id, host_id, fingerprint, subject, issuer, valid_from, valid_until, expired, seen_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            project,
            corelens_discover::hostkeys::host_id(&w.host, w.port),
            c.fingerprint,
            shown(&c.subject),
            shown(&c.issuer),
            c.valid_from,
            c.valid_until,
            c.expired,
            now_ms()
        ],
    )?;
    conn.execute(
        "DELETE FROM api_certificates_waiting WHERE project_id = ?1 AND host_id NOT IN (
            SELECT host_id FROM api_certificates_waiting WHERE project_id = ?1 ORDER BY seen_ms DESC LIMIT ?2)",
        params![project, MOST],
    )?;
    Ok(())
}

/// A name out of a certificate nobody has approved: text a stranger wrote,
/// cut to a line's length and with nothing in it that could redraw the line.
fn shown(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(200)
        .collect()
}

fn list(conn: &Connection, project: &str) -> rusqlite::Result<Vec<WaitingCertificate>> {
    table(conn)?;
    let mut stmt = conn.prepare(
        "SELECT host_id, fingerprint, subject, issuer, valid_from, valid_until, expired
         FROM api_certificates_waiting WHERE project_id = ?1 ORDER BY host_id",
    )?;
    let rows = stmt.query_map(params![project], |r| {
        let id: String = r.get(0)?;
        let (kind, rest) = if let Some(rest) = id.strip_prefix(WINDOWS_PREFIX) {
            ("windows", rest)
        } else if let Some(rest) = id.strip_prefix(WINRM_PREFIX) {
            ("winrm", rest)
        } else if let Some(rest) = id.strip_prefix(TLS_PREFIX) {
            ("api", rest)
        } else {
            ("ssh", id.as_str())
        };
        let usual = match kind {
            "api" => 443,
            "winrm" => corelens_winrm::HTTPS_PORT,
            _ => 22,
        };
        let (host, port) = rest
            .rsplit_once(':')
            .map(|(h, p)| (h.to_string(), p.parse().unwrap_or(usual)))
            .unwrap_or((rest.to_string(), usual));
        Ok(WaitingCertificate {
            kind,
            host,
            port,
            certificate: CertInfo {
                fingerprint: r.get(1)?,
                subject: r.get(2)?,
                issuer: r.get(3)?,
                valid_from: r.get(4)?,
                valid_until: r.get(5)?,
                expired: r.get(6)?,
            },
        })
    })?;
    rows.collect()
}

/// The certificates that wait in the open project; none with no project open.
#[tauri::command(async)]
pub fn api_certificates_waiting(state: State<'_, AppState>) -> CmdResult<Vec<WaitingCertificate>> {
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    list(&conn, &project).map_err(db_err)
}

/// Decides about one: approved, its fingerprint is kept for the device's
/// API; refused, it only stops waiting. `fingerprint` is the one the person
/// was shown, so a certificate that changed since is not approved unseen.
#[tauri::command(async)]
pub fn api_certificate_decide(
    state: State<'_, AppState>,
    kind: String,
    host: String,
    port: u16,
    fingerprint: String,
    approve: bool,
) -> CmdResult<()> {
    let project = open_project(&state).ok_or(NO_PROJECT_OPEN)?;
    let conn = state.db.lock().map_err(db_err)?;
    let prefix = match kind.as_str() {
        "api" => TLS_PREFIX,
        "windows" => WINDOWS_PREFIX,
        "winrm" => WINRM_PREFIX,
        "ssh" => "",
        _ => return Err("That is not something that waits for an approval.".into()),
    };
    decide(&conn, &project, prefix, &host, port, &fingerprint, approve)
}

fn decide(
    conn: &Connection,
    project: &str,
    prefix: &str,
    host: &str,
    port: u16,
    fingerprint: &str,
    approve: bool,
) -> CmdResult<()> {
    table(conn).map_err(db_err)?;
    let id = corelens_discover::hostkeys::host_id(&format!("{prefix}{host}"), port);
    let waits: Option<String> = conn
        .query_row(
            "SELECT fingerprint FROM api_certificates_waiting WHERE project_id = ?1 AND host_id = ?2",
            params![project, id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    let waits = waits.ok_or("That certificate is no longer waiting. Collect from the device again to see the one it shows now.")?;
    if !waits.eq_ignore_ascii_case(fingerprint.trim()) {
        return Err(
            "The device has shown another certificate since. Look at the new fingerprint first."
                .into(),
        );
    }
    if approve && prefix == WINDOWS_PREFIX {
        // The key itself, as for any SSH host, where none is kept; and that
        // the machine with this key is a Windows server.
        let ssh = corelens_discover::hostkeys::host_id(host, port);
        crate::db::remember_host_key(conn, project, &ssh, &waits, now_ms()).map_err(db_err)?;
        conn.execute(
            "INSERT OR REPLACE INTO host_keys (project_id, host_id, fingerprint, first_seen_ms) VALUES (?1, ?2, ?3, ?4)",
            params![project, id, waits, now_ms()],
        )
        .map_err(db_err)?;
    } else if approve {
        crate::db::remember_host_key(conn, project, &id, &waits, now_ms()).map_err(db_err)?;
    }
    conn.execute(
        "DELETE FROM api_certificates_waiting WHERE project_id = ?1 AND host_id = ?2",
        params![project, id],
    )
    .map_err(db_err)?;
    Ok(())
}

/// What waits approved as the window does it, by the kind it is listed as,
/// for other modules' tests.
#[cfg(test)]
pub(crate) fn approve_waiting_for_tests(
    state: &AppState,
    project: &str,
    kind: &str,
    address: &str,
    port: u16,
    key: &str,
) {
    let conn = state.db.lock().unwrap();
    let waiting = list(&conn, project).unwrap();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].kind, kind);
    let prefix = match kind {
        "ssh" => "",
        "winrm" => WINRM_PREFIX,
        _ => WINDOWS_PREFIX,
    };
    decide(&conn, project, prefix, address, port, key, true).unwrap();
}

/// A server's key approved as the window does it, for other modules' tests.
#[cfg(test)]
pub(crate) fn approve_for_tests(
    state: &AppState,
    project: &str,
    address: &str,
    port: u16,
    key: &str,
) {
    wait_for_server(state, project, address, port, key);
    let conn = state.db.lock().unwrap();
    decide(&conn, project, WINDOWS_PREFIX, address, port, key, true).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        conn
    }

    fn met(host: &str, fingerprint: &str, subject: &str) -> AwaitsApproval {
        AwaitsApproval {
            host: format!("tls:{host}"),
            port: 443,
            certificate: CertInfo {
                fingerprint: fingerprint.into(),
                subject: subject.into(),
                ..Default::default()
            },
        }
    }

    /// A device's own key waits beside the others and, approved, is the one
    /// every session with it is held to.
    #[test]
    fn a_device_s_ssh_key_is_kept_as_its_own_once_approved() {
        let conn = db();
        let key = "SHA256:abc";
        let waits = AwaitsApproval {
            host: "192.0.2.20".into(),
            port: 22,
            certificate: CertInfo {
                fingerprint: key.into(),
                ..Default::default()
            },
        };
        keep(&conn, "p1", &waits).unwrap();
        let shown = list(&conn, "p1").unwrap();
        assert_eq!(
            (shown[0].kind, shown[0].host.as_str(), shown[0].port),
            ("ssh", "192.0.2.20", 22)
        );
        decide(&conn, "p1", "", "192.0.2.20", 22, key, true).unwrap();
        assert_eq!(
            crate::db::all_host_keys(&conn, "p1").unwrap(),
            [("192.0.2.20:22".to_string(), key.to_string())]
        );
    }

    /// Only the fingerprint the person was shown is kept, only in their
    /// project, and a refused one leaves nothing.
    #[test]
    fn what_is_approved_is_the_certificate_that_was_shown() {
        let conn = db();
        let (a, b) = ("aa".repeat(32), "bb".repeat(32));
        keep(&conn, "p1", &met("192.0.2.10", &a, "fw1")).unwrap();
        assert_eq!(list(&conn, "p1").unwrap()[0].host, "192.0.2.10");
        assert!(list(&conn, "p2").unwrap().is_empty());
        assert!(decide(&conn, "p2", TLS_PREFIX, "192.0.2.10", 443, &a, true).is_err());

        // It shows another one before the person answers.
        keep(&conn, "p1", &met("192.0.2.10", &b, "fw1")).unwrap();
        assert!(decide(&conn, "p1", TLS_PREFIX, "192.0.2.10", 443, &a, true).is_err());
        assert!(crate::db::all_host_keys(&conn, "p1").unwrap().is_empty());

        decide(&conn, "p1", TLS_PREFIX, "192.0.2.10", 443, &b, true).unwrap();
        assert_eq!(
            crate::db::all_host_keys(&conn, "p1").unwrap(),
            [("tls:192.0.2.10:443".to_string(), b.clone())]
        );
        assert!(list(&conn, "p1").unwrap().is_empty());
        assert!(
            decide(&conn, "p1", TLS_PREFIX, "192.0.2.10", 443, &b, true).is_err(),
            "once"
        );

        keep(&conn, "p1", &met("192.0.2.11", &a, "fw2")).unwrap();
        decide(&conn, "p1", TLS_PREFIX, "192.0.2.11", 443, &a, false).unwrap();
        assert_eq!(crate::db::all_host_keys(&conn, "p1").unwrap().len(), 1);
    }

    /// A kept fingerprint is never replaced through here: a changed
    /// certificate is refused elsewhere, and forgetting the old one is the
    /// person's own step.
    #[test]
    fn an_approval_never_replaces_a_kept_certificate() {
        let conn = db();
        let (a, b) = ("aa".repeat(32), "bb".repeat(32));
        crate::db::remember_host_key(&conn, "p1", "tls:192.0.2.10:443", &a, 1).unwrap();
        keep(&conn, "p1", &met("192.0.2.10", &b, "fw1")).unwrap();
        decide(&conn, "p1", TLS_PREFIX, "192.0.2.10", 443, &b, true).unwrap();
        assert_eq!(crate::db::all_host_keys(&conn, "p1").unwrap()[0].1, a);
    }

    #[test]
    fn a_name_from_a_stranger_cannot_redraw_the_line() {
        let conn = db();
        let subject = format!("fw1\u{202e}\n\u{1b}[2J{}", "x".repeat(900));
        keep(&conn, "p1", &met("192.0.2.10", &"aa".repeat(32), &subject)).unwrap();
        let said = list(&conn, "p1").unwrap()[0].certificate.subject.clone();
        assert!(said.starts_with("fw1[2J") && said.len() == 200, "{said}");
    }

    #[test]
    fn a_deleted_project_takes_what_waited_in_it() {
        let conn = db();
        keep(&conn, "p1", &met("192.0.2.10", &"aa".repeat(32), "fw1")).unwrap();
        crate::db::delete_project(&conn, "p1").unwrap();
        assert!(list(&conn, "p1").unwrap().is_empty());
    }
}
