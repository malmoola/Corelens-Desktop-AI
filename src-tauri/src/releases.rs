//! Whether a firewall runs the newest release its vendor has for it, asked
//! of the firewall itself over the login kept for it
//! (`corelens_advisories::releases` reads the answers).
//!
//! The question is an ordinary read: the same login, the same host key and
//! the same record as any other command. A person asks it from the
//! Inventory; an assistant by running the vendor's command, whose long list
//! is answered with what it says about this device. What a check found is
//! kept per project with when it was made. Where the device gave no answer
//! that is what is kept and said, never a guess.

use corelens_advisories::releases::{
    panos_preferred, standing, FortiMatrix, Listed, Maturity, Release, Standing,
};
use corelens_diagnose::advisories::NewerRelease;
use rusqlite::{params, Connection};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{Manager, State};

use crate::commands::{open_project, AppState};
use crate::mcp::{Activity, Host, Raw, Source};

type CmdResult<T> = Result<T, String>;

/// The vendors whose devices answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    FortiOs,
    PanOs,
}

impl Vendor {
    /// The command that lists the releases.
    pub fn list_command(self) -> &'static str {
        match self {
            Vendor::FortiOs => "diagnose fdsm image-upgrade-matrix",
            Vendor::PanOs => "request system software info preferred",
        }
    }

    fn version_command(self) -> &'static str {
        match self {
            Vendor::FortiOs => "get system status",
            Vendor::PanOs => "show system info",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Vendor::FortiOs => "FortiOS",
            Vendor::PanOs => "PAN-OS",
        }
    }

    /// What the newest release of its list is.
    fn means(self) -> &'static str {
        match self {
            Vendor::FortiOs => "the newest release this FortiGate is offered in its train",
            Vendor::PanOs => "the release Palo Alto Networks prefers for this model in its train",
        }
    }

    /// The vendor whose list `command` asks for, and nothing else of it.
    fn asked_by(command: &str) -> Option<Vendor> {
        [Vendor::FortiOs, Vendor::PanOs]
            .into_iter()
            .find(|v| command.trim().eq_ignore_ascii_case(v.list_command()))
    }

    /// The release in the answer to [`Vendor::version_command`].
    fn running(self, output: &str) -> Option<Release> {
        output.lines().map(str::trim).find_map(|l| match self {
            // `Version: FortiGate-60F v7.6.8,build3744,260101 (GA.M)`
            Vendor::FortiOs => Release::parse(
                l.strip_prefix("Version:")?
                    .split_whitespace()
                    .nth(1)?
                    .split(',')
                    .next()?,
            ),
            Vendor::PanOs => Release::parse(l.strip_prefix("sw-version:")?),
        })
    }
}

/// What one check found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub device: String,
    /// Where it was read: its address, with its port where that is not 22.
    pub address: String,
    pub vendor: Vendor,
    pub running: String,
    pub standing: Standing,
    /// The newest release listed in its train, as it is written.
    pub newest: Option<String>,
    /// Where it has to stop on the way there.
    pub next: Option<String>,
    /// How old the device's own list was, where it says.
    pub list_age_s: Option<u64>,
    pub checked_ms: i64,
}

fn judged(
    vendor: Vendor,
    running: Release,
    output: &str,
) -> (Standing, Option<Listed>, Option<u64>) {
    match vendor {
        Vendor::FortiOs => {
            let matrix = FortiMatrix::parse(output);
            let standing = standing(running, &matrix.offered());
            (standing, matrix.next_step(running), matrix.age_s)
        }
        Vendor::PanOs => (standing(running, &panos_preferred(output)), None, None),
    }
}

impl Checked {
    fn of(vendor: Vendor, device: &str, address: &str, running: Release, output: &str) -> Checked {
        let (standing, next, list_age_s) = judged(vendor, running, output);
        let newest = match &standing {
            Standing::Current { listed }
            | Standing::Behind { listed }
            | Standing::Ahead { listed } => Some(listed.release),
            Standing::NoAnswer => None,
        };
        Checked {
            device: device.to_string(),
            address: address.to_string(),
            vendor,
            running: running.to_string(),
            next: next
                .filter(|n| Some(n.release) != newest)
                .map(|n| n.release.to_string()),
            newest: newest.map(|n| n.to_string()),
            standing,
            list_age_s,
            checked_ms: now_ms(),
        }
    }

    /// In words, for an assistant.
    fn said(&self) -> String {
        let os = self.vendor.name();
        let what = self.vendor.means();
        let mut said = format!("{} runs {os} {}. ", self.device, self.running);
        said.push_str(&match &self.standing {
            Standing::Current { listed: l } => format!("That is {what}: {}.", listed(l)),
            Standing::Behind { listed: l } => format!("There is a newer one: {} is {what}.", listed(l)),
            Standing::Ahead { listed: l } => format!("It is newer than {what}, {}.", listed(l)),
            Standing::NoAnswer => "The device listed no release for its train, so whether there is a newer one is not known. Say that, and do not name one from memory.".to_string(),
        });
        if let Some(next) = &self.next {
            said.push_str(&format!(" The way there stops at {next} first."));
        }
        if let Some(age) = self.list_age_s {
            said.push_str(&format!(" The device's list was {} old.", age_said(age)));
        }
        if self.vendor == Vendor::FortiOs && self.newest.is_some() {
            said.push_str(" This is what the device is offered; Fortinet publishes its recommended release per model separately.");
        }
        said.push_str(" Other trains are not compared: moving to one is a project of its own.");
        said
    }
}

fn listed(l: &Listed) -> String {
    let maturity = match l.maturity {
        Some(Maturity::Mature) => " (Mature)",
        Some(Maturity::Feature) => " (Feature)",
        None => "",
    };
    format!("{}{maturity}", l.release)
}

fn age_said(seconds: u64) -> String {
    match seconds / 3600 {
        0 => "less than an hour".into(),
        1 => "an hour".into(),
        h @ 2..=47 => format!("{h} hours"),
        h => format!("{} days", h / 24),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn db_err(e: impl std::fmt::Display) -> String {
    format!("database error: {e}")
}

/// The table. Made where it is first used, so a database of any version has it.
fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS release_checks (
            project_id TEXT NOT NULL,
            address TEXT NOT NULL,
            found TEXT NOT NULL,
            PRIMARY KEY (project_id, address)
        );",
    )
}

/// A deleted project's go with it.
pub fn forget_project(conn: &Connection, project: &str) -> rusqlite::Result<()> {
    table(conn)?;
    conn.execute(
        "DELETE FROM release_checks WHERE project_id = ?1",
        params![project],
    )?;
    Ok(())
}

fn keep(conn: &Connection, project: &str, c: &Checked) -> rusqlite::Result<()> {
    table(conn)?;
    conn.execute(
        "INSERT OR REPLACE INTO release_checks (project_id, address, found) VALUES (?1, ?2, ?3)",
        params![project, c.address, json!(c).to_string()],
    )?;
    Ok(())
}

/// What the checks of `project` found last, one for each device.
pub fn kept(conn: &Connection, project: &str) -> rusqlite::Result<Vec<Checked>> {
    table(conn)?;
    let mut stmt =
        conn.prepare("SELECT found FROM release_checks WHERE project_id = ?1 ORDER BY address")?;
    let rows = stmt.query_map(params![project], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect())
}

/// How long a check speaks for a device in a diagnosis.
const FRESH_MS: i64 = 30 * 24 * 3600 * 1000;

/// The devices of `project` whose last check, within a month of `now`,
/// found a newer release, by name, as a diagnosis tells of it.
pub(crate) fn newer(
    conn: &Connection,
    project: &str,
    now: i64,
) -> rusqlite::Result<BTreeMap<String, NewerRelease>> {
    Ok(kept(conn, project)?
        .into_iter()
        .filter(|c| now - c.checked_ms < FRESH_MS)
        .filter_map(|c| {
            let Standing::Behind { listed: l } = c.standing else {
                return None;
            };
            Some((
                c.device,
                NewerRelease {
                    running: c.running,
                    newest: listed(&l),
                    means: c.vendor.means().into(),
                    asked: crate::tabular::iso_utc(c.checked_ms)
                        .chars()
                        .take(10)
                        .collect(),
                },
            ))
        })
        .collect())
}

/// `raw`, the answer to a vendor's list, as what it says about the device:
/// its own version is read beside it and the two are compared and kept. Any
/// other command's answer goes through as it is.
pub(crate) async fn compared(host: &Host<'_>, project: &str, arguments: &Value, raw: Raw) -> Raw {
    let asked = arguments
        .get("command")
        .and_then(Value::as_str)
        .and_then(Vendor::asked_by);
    let (Some(vendor), Ok(list)) = (asked, &raw.result) else {
        return raw;
    };
    let mut args = arguments.clone();
    args["command"] = json!(vendor.version_command());
    let version = crate::mcp::run_show_once(host, project, &args).await;
    let running = match version.result {
        Ok(text) => vendor.running(&text),
        Err(e) => {
            return Raw {
                result: Err(format!(
                    "The list of releases was read, and the release the device runs was not: {e}"
                )),
                ..raw
            }
        }
    };
    let Some(running) = running else {
        return Raw {
            result: Err("The list of releases was read, and the release the device runs could not be made out of its answer, so the two were not compared.".into()),
            ..raw
        };
    };
    let found = Checked::of(vendor, &raw.device, &raw.address, running, list);
    if let Ok(conn) = host.state.db.lock() {
        let _ = keep(&conn, project, &found);
    }
    Raw {
        result: Ok(found.said()),
        ..raw
    }
}

/// One device to ask, as the Inventory names it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ask {
    pub target: String,
    pub vendor: Vendor,
}

/// What a check could not be made of, and why.
#[derive(Debug, Clone, Serialize)]
pub struct Unanswered {
    pub target: String,
    pub why: String,
}

/// The most devices one press asks.
const MOST: usize = 200;

/// What the last checks of the open project found; it reaches nothing.
#[tauri::command(async)]
pub fn release_checks(state: State<'_, AppState>) -> CmdResult<Vec<Checked>> {
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    kept(&conn, &project).map_err(db_err)
}

/// Asks each device whether there is a newer release for it, one after the
/// other, and gives back those that could not be asked.
#[tauri::command]
pub async fn release_check(app: tauri::AppHandle, asks: Vec<Ask>) -> CmdResult<Vec<Unanswered>> {
    let state = app.state::<AppState>();
    crate::licence::permit(&state, crate::licence::Action::Check)?;
    let project = open_project(&state).ok_or("Open a project first.")?;
    if asks.len() > MOST {
        return Err(format!(
            "At most {MOST} devices can be asked at once. Filter the table first."
        ));
    }
    state.limiter.allow(crate::ratelimit::Job::Diagnose)?;
    let emit = |_: &Activity| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = Host {
        state: state.inner(),
        templates: crate::collection::templates_dir(&app).ok(),
        ssh_port: 22,
        emit: &emit,
        changes: None,
        emit_change: &emit_change,
        source: Source::Operator,
        app: Some(app.clone()),
    };
    let mut unanswered = Vec::new();
    for ask in asks {
        if open_project(&state).as_deref() != Some(project.as_str()) {
            return Err("Another project was opened, so the rest were not asked.".into());
        }
        let args = json!({ "target": ask.target, "command": ask.vendor.list_command() });
        if let Err(e) = crate::mcp::run_show(&host, &project, &args).await.result {
            let secrets = crate::mcp::vault_secrets(&state);
            unanswered.push(Unanswered {
                target: ask.target,
                why: crate::mcp::redact::gate(&e, &secrets)
                    .unwrap_or_else(|_| crate::mcp::redact::WITHHELD.into()),
            });
        }
    }
    Ok(unanswered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::fake_device::{FakeDevice, FakeKind};

    const MATRIX: &str = "Last update: 50223 secs ago. Total: 294\n\
v7.6.8.(b3744) -> v8.0.3.F(b253)        (id:08000000FIMG0024200003)\n\
v7.6.8.(b3744) -> v7.6.9.M(b3752)       (id:07006000FIMG0024206009)\n";

    #[test]
    fn the_release_a_device_runs_is_read_from_its_own_words() {
        let forti = "Version: FortiGate-60F v7.6.8,build3744,260101 (GA.M)\nFirmware Signature: certified\n";
        assert_eq!(Vendor::FortiOs.running(forti), Release::parse("7.6.8"));
        let pan = "hostname: fw\nsw-version: 10.2.10-h5\napp-version: 8900-1\n";
        assert_eq!(Vendor::PanOs.running(pan), Release::parse("10.2.10-h5"));
        assert_eq!(Vendor::PanOs.running("sw-version: ?"), None);
    }

    #[test]
    fn no_answer_names_no_release() {
        let c = Checked::of(
            Vendor::PanOs,
            "FW1",
            "192.0.2.1",
            Release::parse("11.1.4").unwrap(),
            "Server error\n",
        );
        assert_eq!((c.newest.clone(), &c.standing), (None, &Standing::NoAnswer));
        assert!(c.said().contains("is not known"), "{}", c.said());
    }

    /// The vendor's command, run as any read is, is answered with what the
    /// list says about this device, and that is kept for the Inventory.
    #[tokio::test]
    async fn a_fortigate_is_asked_over_its_own_login_and_the_answer_is_kept() {
        let dev = FakeDevice::start_as(FakeKind::FortiOs).await;
        dev.answer(Vendor::FortiOs.list_command(), MATRIX);
        dev.answer(
            "get system status",
            "Version: FortiGate-60F v7.6.8,build3744,260101 (GA.M)\n",
        );
        let state = crate::mcp::roundtrip::app_state_as("EDGE-9", true);
        *state.open_project.lock().unwrap() = Some("p1".into());
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let host = Host {
            state: &state,
            templates: None,
            ssh_port: dev.port,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source: Source::Chat {
                provider: "test".into(),
                model: "m".into(),
            },
            app: None,
        };
        let args = json!({ "target": "EDGE-9", "command": Vendor::FortiOs.list_command() });
        let said = crate::mcp::run_show(&host, "p1", &args)
            .await
            .result
            .unwrap();
        assert!(
            said.contains("runs FortiOS 7.6.8") && said.contains("7.6.9 (Mature)"),
            "{said}"
        );
        assert!(said.contains("13 hours old"), "{said}");
        assert!(!said.contains("8.0.3"), "{said}");
        let conn = state.db.lock().unwrap();
        let found = kept(&conn, "p1").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].newest.as_deref(), Some("7.6.9"));
        let now = found[0].checked_ms;
        let told = newer(&conn, "p1", now).unwrap();
        assert_eq!(told["EDGE-9"].newest, "7.6.9 (Mature)");
        assert!(newer(&conn, "p1", now + FRESH_MS).unwrap().is_empty());
        forget_project(&conn, "p1").unwrap();
        assert!(kept(&conn, "p1").unwrap().is_empty());
    }
}
