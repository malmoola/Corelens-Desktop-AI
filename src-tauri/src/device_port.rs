//! Which port a login to a device goes to: one rule, in one place.
//!
//! Everything that logs in to a device asks here: a port typed for this
//! one action first, else the device's own (kept with it in the document),
//! else the port a run last logged in to it on, else the protocol's own.
//! A command that dialled 22 because nobody handed it a port reached
//! nothing on a device that answers elsewhere, or, behind a port forward,
//! reached another box.
//!
//! The page knows the document as it is being edited, so a command it
//! sends carries the typed port or the device's own, and [`for_page`] adds
//! the rest. What reads the saved document (the assistants' tools,
//! Diagnose, the change pipeline) goes through [`of_device`].

use corelens_discover::ssh::SshOptions;
use rusqlite::{params, Connection};
use serde_json::Value;

use crate::mcp::project::{self, Device};

/// How a device's command line is logged in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Ssh,
    Telnet,
}

impl Over {
    /// The protocol's own port: what a device answers on unless something
    /// says otherwise.
    pub fn usual(self) -> u16 {
        match self {
            Over::Ssh => 22,
            Over::Telnet => 23,
        }
    }

    /// The field of a device in the document that holds its own.
    fn field(self) -> &'static str {
        match self {
            Over::Ssh => "sshPort",
            Over::Telnet => "telnetPort",
        }
    }
}

/// The rule.
pub fn choose(typed: Option<u16>, own: Option<u16>, run: Option<u16>, usual: u16) -> u16 {
    [typed, own, run]
        .into_iter()
        .flatten()
        .find(|p| *p != 0)
        .unwrap_or(usual)
}

/// The port a device keeps for itself in the document, where it has one.
pub fn own(data: &Value, over: Over) -> Option<u16> {
    data.get(over.field())
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p != 0)
}

/// What a run met at an address: the port it logged in on, and what the
/// device there calls itself, where it said.
struct Met {
    port: u16,
    name: String,
}

/// Every login a run made at `address` over this protocol, the newest
/// first.
fn met_at(conn: &Connection, project_id: &str, address: &str, over: Over) -> Vec<Met> {
    let telnet = over == Over::Telnet;
    let mut met: Vec<(i64, Option<i64>, String)> = Vec::new();
    // A run of this version keeps the port with the device, and nought for
    // a device it knows no port of (reached through a neighbour, read over
    // an API): such a row says nothing here. One of an earlier version kept
    // what the whole run was pointed at.
    if let Ok(mut st) = conn.prepare(
        "SELECT d.collected_at,
                CASE WHEN d.login_port IS NOT NULL THEN d.login_port
                     WHEN COALESCE(json_extract(r.scope, '$.transport'), 'ssh') = 'telnet' AND json_extract(r.scope, '$.port') = 22 THEN 23
                     ELSE json_extract(r.scope, '$.port') END,
                d.prompt
         FROM collection_devices d JOIN collection_runs r ON r.id = d.run_id
         WHERE r.project_id = ?1 AND d.host = ?2 COLLATE NOCASE
           AND (d.login_port > 0 OR (d.login_port IS NULL AND d.failure IS NULL AND r.source = 'live' AND r.scope IS NOT NULL))
           AND COALESCE(d.login_telnet, COALESCE(json_extract(r.scope, '$.transport'), 'ssh') = 'telnet') = ?3",
    ) {
        if let Ok(rows) = st.query_map(params![project_id, address.trim(), telnet], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))
        }) {
            met.extend(
                rows.flatten()
                    .map(|(at, port, prompt)| (at, port, project::hostname_from_prompt(&prompt))),
            );
        }
    }
    // A crawl keeps each device whole. The runs a collection's topology is
    // kept as are the collection above, seen again.
    if let Ok(mut st) = conn.prepare(&format!(
        "SELECT r.taken_at, json_extract(d.device, '$.{field}'), COALESCE(json_extract(d.device, '$.hostname'), '')
         FROM crawl_run_devices d JOIN crawl_runs r ON r.id = d.run_id
         WHERE r.project_id = ?1 AND r.id NOT LIKE 'topo-%'
           AND json_extract(d.device, '$.address') = ?2 COLLATE NOCASE
           AND json_extract(d.device, '$.{field}') IS NOT NULL",
        field = over.field()
    )) {
        if let Ok(rows) = st.query_map(params![project_id, address.trim()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        }) {
            met.extend(rows.flatten());
        }
    }
    met.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    met.into_iter()
        .filter_map(|(_, port, name)| {
            let port = u16::try_from(port?).ok().filter(|p| *p != 0)?;
            Some(Met { port, name })
        })
        .collect()
}

/// The port a run last met `device` on at `address`, of the logins `met`
/// there, the newest first; for no device named, the
/// one device drawn there, or, where none is drawn, whatever answered. Two
/// boxes can answer on one address at two ports, so a login counts only
/// where the box called itself what the drawn device carries as a name
/// itself (its label, host name or DNS name). A name the device has only
/// because discovery met it at the address is no word for that: the box
/// behind the other port has one too. Where no login there gave a name, the
/// newest counts. A port another device drawn at the address keeps is that
/// device's, never this one's.
///
/// At an address of the entry other than the one it is managed on the
/// session is the box's that discovery met there, whatever it is called;
/// where runs met boxes of several names there on several ports, none is
/// taken.
fn of_its_run(
    met: &[Met],
    drawn: &[Device],
    device: Option<&Device>,
    address: &str,
    over: Over,
) -> Option<u16> {
    let newest = met.first()?;
    let mut there: Vec<&Device> = Vec::new();
    for d in drawn.iter().filter(|d| d.answers_at(address)) {
        if !there.iter().any(|x| x.same_as(d)) {
            there.push(d);
        }
    }
    let device = match (device, there.as_slice()) {
        (Some(d), _) => d,
        (None, []) => return Some(newest.port),
        (None, [one]) => one,
        // Which of them is asked about is not said.
        (None, _) => return None,
    };
    let managed = device
        .target()
        .is_none_or(|t| t.eq_ignore_ascii_case(address.trim()));
    let port = if managed {
        met.iter()
            .find(|m| device.calls_itself(&m.name))
            .or_else(|| met.iter().all(|m| m.name.is_empty()).then_some(newest))?
            .port
    } else {
        let other = |m: &Met| m.port != newest.port && !project::same_name(&m.name, &newest.name);
        if met.iter().any(other) {
            return None;
        }
        newest.port
    };
    let claimed = there
        .iter()
        .any(|d| !device.same_as(d) && own_of(drawn, d, over) == Some(port));
    (!claimed).then_some(port)
}

/// Whether a device drawn at `address`, other than `device`, keeps `port`
/// as its own SSH port.
pub fn kept_by_another(drawn: &[Device], device: &Device, address: &str, port: u16) -> bool {
    drawn
        .iter()
        .filter(|d| d.answers_at(address) && !device.same_as(d))
        .any(|d| own_of(drawn, d, Over::Ssh) == Some(port))
}

/// The SSH port `device` keeps itself for a session to `address`: none at
/// another address of its entry than the one it is managed on.
pub fn kept(drawn: &[Device], device: &Device, address: &str) -> Option<u16> {
    device
        .target()
        .is_none_or(|t| t.eq_ignore_ascii_case(address.trim()))
        .then(|| own_of(drawn, device, Over::Ssh))
        .flatten()
}

/// The SSH port `device`, one of the saved document's `drawn`, is logged in
/// to on at `address`: its own at the address it is managed on, else its
/// run's, else `usual`. At another address of its entry, which is dialled
/// only where discovery met another device there, its own port says
/// nothing.
pub fn of_device(
    conn: &Connection,
    project_id: &str,
    drawn: &[Device],
    device: &Device,
    address: &str,
    usual: u16,
) -> u16 {
    choose(
        None,
        kept(drawn, device, address),
        of_its_run(
            &met_at(conn, project_id, address, Over::Ssh),
            drawn,
            Some(device),
            address,
            Over::Ssh,
        ),
        usual,
    )
}

/// The device's own port, read from the drawing asked about, else from
/// another drawing of the same device.
fn own_of(drawn: &[Device], device: &Device, over: Over) -> Option<u16> {
    own(&device.data, over).or_else(|| {
        drawn
            .iter()
            .filter(|d| device.same_as(d))
            .find_map(|d| own(&d.data, over))
    })
}

/// The own port of the drawn device a run knows as `name` at `address`:
/// the one device drawn there, or, of several, the one that goes by the
/// name.
pub fn own_at(drawn: &[Device], address: &str, name: &str, over: Over) -> Option<u16> {
    let mut there: Vec<&Device> = project::distinct(drawn)
        .into_iter()
        .filter(|d| d.answers_at(address))
        .collect();
    if there.len() > 1 {
        there.retain(|d| d.calls_itself(name));
    }
    match there.as_slice() {
        [one] => own_of(drawn, one, over),
        _ => None,
    }
}

/// The port for a command the page sends about the device at `address`.
/// `given` is the port typed for it or the device's own, which the page
/// reads from the document in front of the person, and `node` the drawn
/// device it is about, where the page says which.
pub fn for_page(
    state: &crate::commands::AppState,
    node: Option<&str>,
    address: &str,
    given: Option<u16>,
    over: Over,
) -> u16 {
    if let Some(port) = given.filter(|p| *p != 0) {
        return port;
    }
    let run = crate::commands::open_project(state).and_then(|project_id| {
        let conn = state.db.lock().ok()?;
        run_at(&conn, &project_id, node, address, over)
    });
    choose(None, None, run, over.usual())
}

/// The port a run last logged in to the drawn device `node` on at
/// `address`, whether or not the device keeps one of its own; without a
/// node, to the device drawn there.
fn run_at(
    conn: &Connection,
    project_id: &str,
    node: Option<&str>,
    address: &str,
    over: Over,
) -> Option<u16> {
    // Nothing is read of the document where no run says anything.
    let met = met_at(conn, project_id, address, over);
    met.first()?;
    let drawn = crate::db::load_project(conn, project_id)
        .ok()
        .flatten()
        .map(|p| project::devices(&p.document))
        .unwrap_or_default();
    // A device not saved yet, or whose address was typed since, is asked
    // about by the address.
    let device = drawn
        .iter()
        .find(|d| Some(d.id.as_str()) == node && d.answers_at(address));
    of_its_run(&met, &drawn, device, address, over)
}

/// The session options for a login on `port`, everything else as usual.
pub fn ssh_options(port: u16) -> SshOptions {
    SshOptions {
        port,
        ..SshOptions::default()
    }
}

/// An address and the port on it as a person reads it: the address alone
/// where the port is SSH's own.
pub fn place(address: &str, port: u16) -> String {
    if port == 22 {
        address.to_string()
    } else if address.contains(':') {
        format!("[{address}]:{port}")
    } else {
        format!("{address}:{port}")
    }
}

/// A device and where it was logged in to, as the log of logins says it:
/// its name, and its address with the port where that is not 22.
pub fn called_at(name: &str, address: &str, port: u16) -> String {
    format!("{name} ({})", place(address, port))
}

/// What several devices, or a list of targets, are called there where one
/// line is kept for them all: `what`, and the ports they are dialled on
/// where any of those is not 22.
pub fn dialled_on(what: &str, ports: impl IntoIterator<Item = u16>) -> String {
    let ports: std::collections::BTreeSet<u16> = ports.into_iter().collect();
    if ports.iter().all(|p| *p == 22) {
        return what.to_string();
    }
    let said: Vec<String> = ports.iter().map(u16::to_string).collect();
    match said.as_slice() {
        [one] => format!("{what} (port {one})"),
        many => format!("{what} (ports {})", many.join(", ")),
    }
}

/// The port a run last logged in to the drawn device `node_id` on at
/// `address`: what the inspector says an empty field stands for, and what
/// decides whether the usual port typed there has to be kept. Said while
/// the device keeps a port of its own as well, and none where no run
/// logged in to it.
#[tauri::command(async)]
pub fn device_run_port(
    state: tauri::State<'_, crate::commands::AppState>,
    project_id: String,
    address: String,
    telnet: bool,
    node_id: Option<String>,
) -> Result<Option<u16>, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let over = if telnet { Over::Telnet } else { Over::Ssh };
    Ok(run_at(
        &conn,
        project_id.trim(),
        node_id.as_deref(),
        &address,
        over,
    ))
}

#[cfg(test)]
mod tests;
