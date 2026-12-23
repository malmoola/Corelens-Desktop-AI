//! The diagram changed by an assistant: a request the window carries out.
//!
//! The open diagram lives in the window, not here: its pages, its undo
//! history and its guard against changes in view only. So a tool that
//! changes it does not write anything itself. It checks the call, puts a
//! request where the window hears it, and waits a short time for the
//! window to say what it drew. The window applies the whole request as one
//! undo step or none of it, saves, and answers.
//!
//! No device is touched by either tool, and nothing here can reach one.
//! Both are refused while the application is view only, here before the
//! window is asked and in the window by its own guard.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;

use super::{Host, Raw, Source};

/// The event the window hears the waiting requests on.
pub const EVENT: &str = "corelens://diagram-requests";
/// The app setting that lets an assistant over the bridge change the
/// diagram ("1"); off unless the engineer ticks it in Settings > AI. The
/// application's own chat does not need it.
pub const MCP_TOOLS_KEY: &str = "aiDiagramTools";
/// The ledger's records of a change to the diagram an assistant asked
/// for: the request, and what the window said came of it.
pub const REQUESTED: &str = "diagram.requested";
pub const CHANGED: &str = "diagram.changed";
pub const NOT_CHANGED: &str = "diagram.not_changed";
/// The tools answered here.
pub const TOOLS: &[&str] = &["edit_diagram", "draw_discovery"];

/// How long the window has to change a page, and to draw a run (whose
/// topology it has to ask for first).
const EDIT_WAIT_SECS: u64 = 30;
const DRAW_WAIT_SECS: u64 = 60;
/// The most of the window's answer that is passed on.
const ANSWER_CHARS: usize = 4_000;

/// What the window is asked to do.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: String,
    pub project_id: String,
    /// `edit_diagram` or `draw_discovery`.
    pub tool: String,
    /// Who asked, as the status line names them.
    pub asked_by: String,
    pub created_ms: i64,
    /// The call's arguments, checked, in the window's spelling.
    pub args: Value,
    /// The devices the call names that are devices of the saved project,
    /// each by the name it was given and the id of its drawing: the same
    /// answer every other tool gives for that name.
    pub known: BTreeMap<String, String>,
}

/// What the window says came of a request.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub ok: bool,
    pub text: String,
}

type Sink = Arc<dyn Fn(&[Request]) + Send + Sync>;
type Waiting = (Request, Option<oneshot::Sender<Answer>>);

/// The requests the window has not answered yet.
#[derive(Default)]
pub struct Waits {
    waiting: Mutex<Vec<Waiting>>,
    sink: Mutex<Option<Sink>>,
    made: std::sync::atomic::AtomicU64,
}

impl Waits {
    /// Tells `sink` the waiting list whenever it changes.
    pub fn report_to(&self, sink: impl Fn(&[Request]) + Send + Sync + 'static) {
        if let Ok(mut s) = self.sink.lock() {
            *s = Some(Arc::new(sink));
        }
    }

    pub fn list(&self) -> Vec<Request> {
        self.waiting
            .lock()
            .map(|w| w.iter().map(|(r, _)| r.clone()).collect())
            .unwrap_or_default()
    }

    fn changed(&self) {
        let list = self.list();
        let sink = self.sink.lock().ok().and_then(|s| s.clone());
        if let Some(sink) = sink {
            sink(&list);
        }
    }

    /// An id no other request of this run of the application has.
    fn next_id(&self) -> String {
        let n = self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        format!("dgm-{}-{n}", crate::db::now_ms())
    }

    fn add(&self, r: Request) -> oneshot::Receiver<Answer> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut w) = self.waiting.lock() {
            w.push((r, Some(tx)));
        }
        self.changed();
        rx
    }

    fn withdraw(&self, id: &str) {
        let had = self
            .waiting
            .lock()
            .map(|mut w| {
                let before = w.len();
                w.retain(|(r, _)| r.id != id);
                before != w.len()
            })
            .unwrap_or(false);
        if had {
            self.changed();
        }
    }

    /// The window's answer to a request, handed to the call that waits.
    pub fn done(&self, id: &str, answer: Answer) -> Result<(), String> {
        const GONE: &str = "That request is no longer waiting for an answer.";
        let tx = {
            let mut w = self.waiting.lock().map_err(|_| "busy")?;
            let at = w.iter().position(|(r, _)| r.id == id).ok_or(GONE)?;
            w.remove(at).1
        };
        self.changed();
        tx.ok_or(GONE)?.send(answer).map_err(|_| GONE.to_string())
    }
}

/// Takes a waiting request away when the call that made it ends without an
/// answer (the chat stopped, the time ran out): the window is not left
/// drawing for nobody.
struct Withdraw<'a> {
    waits: &'a Waits,
    id: String,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        self.waits.withdraw(&self.id);
    }
}

/// Why an assistant over the bridge may not change the diagram now, if it
/// may not.
pub fn refused(conn: &rusqlite::Connection) -> Option<String> {
    let on = crate::db::all_settings(conn)
        .unwrap_or_default()
        .get(MCP_TOOLS_KEY)
        .map(String::as_str)
        == Some("1");
    (!on).then(|| {
        "The diagram is not open to assistants connected through the bridge. The engineer can allow it in Settings > AI > \"Let assistants connected through the bridge change the diagram\"; until then, say what you would draw and let them draw it.".to_string()
    })
}

fn raw(result: Result<String, String>) -> Raw {
    Raw {
        result,
        device: String::new(),
        address: String::new(),
        command: String::new(),
    }
}

/// One thing to add that the project does not hold.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Added {
    name: String,
    kind: Option<String>,
    address: Option<String>,
    mac: Option<String>,
    vendor: Option<String>,
    model: Option<String>,
    note: Option<String>,
}

/// One link to draw.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all(serialize = "camelCase"))]
struct Connect {
    a: String,
    a_port: Option<String>,
    b: String,
    b_port: Option<String>,
    label: Option<String>,
}

/// `edit_diagram`'s arguments, as the model writes them and as the window
/// reads them.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all(serialize = "camelCase"))]
struct Edit {
    #[serde(skip_serializing_if = "Option::is_none")]
    diagram_page: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_page: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rename_to: Option<String>,
    #[serde(default)]
    place: Vec<String>,
    #[serde(default)]
    add: Vec<Added>,
    #[serde(default)]
    connect: Vec<Connect>,
    #[serde(default)]
    remove: Vec<String>,
    #[serde(default)]
    keep_only: Vec<String>,
    #[serde(default)]
    even_if_last: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    arrange: Option<String>,
}

/// `draw_discovery`'s arguments.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Draw {
    run: Option<String>,
    #[serde(default)]
    only: Vec<String>,
    #[serde(default)]
    around: Vec<String>,
    hops: Option<u32>,
    diagram_page: Option<String>,
    new_page: Option<String>,
}

/// A name, a port or a note as an assistant may give one: no control
/// characters, not blank, within its length.
fn text(what: &str, value: &str, most: usize) -> Result<String, String> {
    let v = value.trim();
    if v.is_empty() {
        return Err(format!("{what} is blank."));
    }
    if v.chars().count() > most {
        return Err(format!("{what} is longer than {most} characters."));
    }
    if v.chars().any(char::is_control) {
        return Err(format!("{what} holds a control character."));
    }
    Ok(v.to_string())
}

fn optional(what: &str, value: &Option<String>, most: usize) -> Result<Option<String>, String> {
    match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => text(what, v, most).map(Some),
        None => Ok(None),
    }
}

fn names(what: &str, list: &[String], most: usize) -> Result<Vec<String>, String> {
    if list.len() > most {
        return Err(format!("{what} takes at most {most} names in one call."));
    }
    let mut out: Vec<String> = Vec::new();
    for n in list {
        let n = text(&format!("A name in {what}"), n, 255)?;
        if out.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
            return Err(format!("{what} names \"{n}\" twice."));
        }
        out.push(n);
    }
    Ok(out)
}

/// A MAC address in any common spelling, as `aa:bb:cc:dd:ee:ff`.
fn mac(value: &str) -> Result<String, String> {
    let hex: String = value
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | '.' | ' '))
        .collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "\"{}\" is not a MAC address: twelve hexadecimal digits.",
            value.trim()
        ));
    }
    let hex = hex.to_ascii_lowercase();
    Ok((0..6)
        .map(|i| &hex[i * 2..i * 2 + 2])
        .collect::<Vec<_>>()
        .join(":"))
}

/// A page name as given, checked.
fn page_names(
    diagram_page: &Option<String>,
    new_page: &Option<String>,
) -> Result<(Option<String>, Option<String>), String> {
    let diagram_page = optional("diagram_page", diagram_page, 80)?;
    let new_page = optional("new_page", new_page, 80)?;
    if diagram_page.is_some() && new_page.is_some() {
        return Err(
            "Give new_page to make a page or diagram_page to change one that exists, not both."
                .into(),
        );
    }
    Ok((diagram_page, new_page))
}

/// `edit_diagram`'s arguments checked and tidied, or the first thing wrong
/// with them.
fn checked_edit(arguments: &Value) -> Result<Edit, String> {
    let e: Edit = super::tools::args("edit_diagram", arguments)?;
    let (diagram_page, new_page) = page_names(&e.diagram_page, &e.new_page)?;
    let rename_to = optional("rename_to", &e.rename_to, 80)?;
    let place = names("place", &e.place, 200)?;
    let remove = names("remove", &e.remove, 500)?;
    // A name twice in keep_only keeps the same device: no harm, said once.
    let mut keep_only: Vec<String> = Vec::new();
    if e.keep_only.len() > 500 {
        return Err("keep_only takes at most 500 names in one call.".into());
    }
    for n in &e.keep_only {
        let n = text("A name in keep_only", n, 255)?;
        if !keep_only.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
            keep_only.push(n);
        }
    }
    if !remove.is_empty() && !keep_only.is_empty() {
        return Err("Give remove or keep_only, not both: keep_only already takes everything else off the page.".into());
    }
    if e.add.len() > 200 {
        return Err("add takes at most 200 things in one call.".into());
    }
    let mut add: Vec<Added> = Vec::new();
    for a in &e.add {
        let name = text("A name in add", &a.name, 120)?;
        if add.iter().any(|x| x.name.eq_ignore_ascii_case(&name)) {
            return Err(format!("add names \"{name}\" twice."));
        }
        if place.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
            return Err(format!("\"{name}\" is in both place and add: place shows a device the project has, add makes one it does not."));
        }
        let kind = optional("kind", &a.kind, 40)?;
        if let Some(k) = &kind {
            if !corelens_mcp::tools::DIAGRAM_KINDS.contains(&k.as_str()) {
                return Err(format!(
                    "\"{k}\" is not a kind Corelens draws. The kinds: {}.",
                    corelens_mcp::tools::DIAGRAM_KINDS.join(", ")
                ));
            }
        }
        let address = optional("address", &a.address, 64)?;
        if let Some(ip) = &address {
            if ip.parse::<std::net::IpAddr>().is_err() {
                return Err(format!(
                    "\"{ip}\" is not an IP address; leave address out where none is known."
                ));
            }
        }
        let mac = match optional("mac", &a.mac, 32)? {
            Some(m) => Some(mac(&m)?),
            None => None,
        };
        add.push(Added {
            name,
            kind,
            address,
            mac,
            vendor: optional("vendor", &a.vendor, 80)?,
            model: optional("model", &a.model, 80)?,
            note: optional("note", &a.note, 300)?,
        });
    }
    for r in &remove {
        if place.iter().any(|p| p.eq_ignore_ascii_case(r))
            || add.iter().any(|a| a.name.eq_ignore_ascii_case(r))
        {
            return Err(format!("\"{r}\" is both drawn and removed in one call."));
        }
    }
    if e.connect.len() > 400 {
        return Err("connect takes at most 400 links in one call.".into());
    }
    let mut connect = Vec::new();
    for c in &e.connect {
        let a = text("A link's end a", &c.a, 255)?;
        let b = text("A link's end b", &c.b, 255)?;
        if a.eq_ignore_ascii_case(&b) {
            return Err(format!(
                "A link joins two devices; both ends of one are \"{a}\"."
            ));
        }
        connect.push(Connect {
            a,
            a_port: optional("a_port", &c.a_port, 64)?,
            b,
            b_port: optional("b_port", &c.b_port, 64)?,
            label: optional("label", &c.label, 80)?,
        });
    }
    let arrange = optional("arrange", &e.arrange, 16)?;
    if arrange
        .as_deref()
        .is_some_and(|a| !matches!(a, "layers" | "keep"))
    {
        return Err("arrange is layers (lay the page out by what connects to what) or keep (place only what is new).".into());
    }
    if new_page.is_none()
        && rename_to.is_none()
        && place.is_empty()
        && add.is_empty()
        && connect.is_empty()
        && remove.is_empty()
        && keep_only.is_empty()
        && arrange.is_none()
    {
        return Err("edit_diagram was asked for nothing: give new_page, place, add, connect, remove, keep_only, rename_to or arrange.".into());
    }
    if e.even_if_last && remove.is_empty() && keep_only.is_empty() {
        return Err("even_if_last goes with remove or keep_only.".into());
    }
    Ok(Edit {
        diagram_page,
        new_page,
        rename_to,
        place,
        add,
        connect,
        remove,
        keep_only,
        even_if_last: e.even_if_last,
        arrange,
    })
}

/// The run `draw_discovery` draws: the one named, or the newest finished
/// collection run, else the newest crawl; and which kind it is.
fn run_to_draw(
    conn: &rusqlite::Connection,
    project: &str,
    wanted: Option<&str>,
) -> Result<(String, &'static str), String> {
    let collections = crate::collection_db::list_runs(conn, project).unwrap_or_default();
    let crawl = |id: Option<&str>| -> Option<String> {
        match id {
            Some(id) => conn
                .query_row(
                    "SELECT id FROM crawl_runs WHERE project_id = ?1 AND id = ?2",
                    rusqlite::params![project, id],
                    |r| r.get::<_, String>(0),
                )
                .ok(),
            None => conn
                .query_row(
                    "SELECT id FROM crawl_runs WHERE project_id = ?1 ORDER BY taken_at DESC LIMIT 1",
                    rusqlite::params![project],
                    |r| r.get::<_, String>(0),
                )
                .ok(),
        }
    };
    let reached = |id: &str| {
        crate::collection_db::list_devices(conn, id)
            .map(|d| d.iter().filter(|x| x.failure.is_none()).count())
            .unwrap_or(0)
    };
    match wanted {
        Some(id) => {
            if let Some(r) = collections.iter().find(|r| r.id == id) {
                if r.plan_only {
                    return Err(format!("Run {id} was a preview of a plan: it read no device, so there is nothing to draw."));
                }
                if reached(&r.id) == 0 {
                    return Err(format!("Run {id} reached no device, so there is nothing to draw. get_discovery_status says why each one failed."));
                }
                return Ok((r.id.clone(), "collection"));
            }
            crawl(Some(id)).map(|id| (id, "crawl")).ok_or_else(|| {
                format!("This project has no discovery run {id}. corelens_status lists its runs.")
            })
        }
        None => {
            if let Some(r) = collections
                .iter()
                .find(|r| !r.plan_only && reached(&r.id) > 0)
            {
                return Ok((r.id.clone(), "collection"));
            }
            crawl(None).map(|id| (id, "crawl")).ok_or_else(|| {
                "Nothing has been discovered in this project yet, so there is nothing to draw. Start a discovery first (propose_discovery), wait for it to end, then draw it.".to_string()
            })
        }
    }
}

/// `edit_diagram` and `draw_discovery`: check the call, hand it to the
/// window, and say what the window drew.
pub async fn tool(host: &Host<'_>, project: &str, name: &str, arguments: &Value) -> Raw {
    let seconds = if name == "draw_discovery" {
        DRAW_WAIT_SECS
    } else {
        EDIT_WAIT_SECS
    };
    tool_within(
        host,
        project,
        name,
        arguments,
        std::time::Duration::from_secs(seconds),
    )
    .await
}

/// [`tool`], waiting `wait` for the window.
async fn tool_within(
    host: &Host<'_>,
    project: &str,
    name: &str,
    arguments: &Value,
    wait: std::time::Duration,
) -> Raw {
    let state = host.state;
    // View only, and an administrator's policy, before anything is asked
    // of the window.
    if let Err(no) = crate::licence::permit(state, crate::licence::Action::Edit) {
        return raw(Err(no));
    }
    let draw = name == "draw_discovery";
    let (args, known) = {
        let conn = match state.db.lock() {
            Ok(c) => c,
            Err(_) => return raw(Err("The local database is busy; ask again.".into())),
        };
        if matches!(host.source, Source::Mcp { .. }) {
            if let Some(no) = refused(&conn) {
                return raw(Err(no));
            }
        }
        if draw {
            let d: Draw = match super::tools::args(name, arguments) {
                Ok(d) => d,
                Err(e) => return raw(Err(e)),
            };
            let checked = (|| -> Result<Value, String> {
                let (diagram_page, new_page) = page_names(&d.diagram_page, &d.new_page)?;
                let only = names("only", &d.only, 200)?;
                let around = names("around", &d.around, 50)?;
                if !only.is_empty() && !around.is_empty() {
                    return Err("Give only (just these devices) or around (these and their neighbours), not both.".into());
                }
                if d.hops.is_some() && around.is_empty() {
                    return Err("hops goes with around: how far from those devices to draw.".into());
                }
                let hops = d.hops.unwrap_or(1);
                if hops > 3 {
                    return Err("hops is 0 to 3.".into());
                }
                let wanted = optional("run", &d.run, 128)?;
                let (run, kind) = run_to_draw(&conn, project, wanted.as_deref())?;
                Ok(serde_json::json!({
                    "run": run,
                    "runKind": kind,
                    "only": only,
                    "around": around,
                    "hops": hops,
                    "diagramPage": diagram_page,
                    "newPage": new_page,
                }))
            })();
            match checked {
                Ok(v) => (v, BTreeMap::new()),
                Err(e) => return raw(Err(e)),
            }
        } else {
            let e = match checked_edit(arguments) {
                Ok(e) => e,
                Err(e) => return raw(Err(e)),
            };
            // The names the read tools would resolve, resolved the way they
            // do, so the window finds the same device for each.
            let mut known = BTreeMap::new();
            if let Ok(Some(package)) = crate::db::load_project(&conn, project) {
                let all = super::devices_named(&conn, project, &package.document);
                let asked = e
                    .place
                    .iter()
                    .chain(&e.remove)
                    .chain(&e.keep_only)
                    .chain(e.connect.iter().flat_map(|c| [&c.a, &c.b]));
                for n in asked {
                    if let Ok(d) = super::project::resolve(&all, n) {
                        known.insert(n.clone(), d.id.clone());
                    }
                }
            }
            match serde_json::to_value(&e) {
                Ok(v) => (v, known),
                Err(e) => return raw(Err(e.to_string())),
            }
        }
    };
    let Some(waits) = host.changes.map(|h| &h.diagrams) else {
        return raw(Err(
            "The diagram is changed in the Corelens window, and it is not open.".into(),
        ));
    };
    let id = waits.next_id();
    let request = Request {
        id: id.clone(),
        project_id: project.to_string(),
        tool: name.to_string(),
        asked_by: host.source.describe(),
        created_ms: crate::db::now_ms(),
        args,
        known,
    };
    // In the ledger before the window is asked: who asked for what, with
    // every name the call gave, so that what left a project is on record
    // after the activity list has been pruned.
    let secrets = super::vault_secrets(state);
    super::ledger::note_logged(
        state,
        &secrets,
        Some(project),
        REQUESTED,
        &host.source.describe(),
        serde_json::json!({ "request": id, "tool": name, "arguments": request.args }),
    );
    let rx = waits.add(request);
    let _guard = Withdraw {
        waits,
        id: id.clone(),
    };
    let answer = tokio::time::timeout(wait, rx).await;
    // What the window says it did: the page, the counts, and the devices
    // that left the project, in its own words.
    if let Ok(Ok(a)) = &answer {
        super::ledger::note_logged(
            state,
            &secrets,
            Some(project),
            if a.ok { CHANGED } else { NOT_CHANGED },
            &host.source.describe(),
            serde_json::json!({ "request": id, "tool": name, "summary": a.text }),
        );
    }
    raw(match answer {
        Err(_) => Err(format!("The Corelens window did not answer within {} seconds. get_diagram shows whether anything was drawn.", wait.as_secs())),
        Ok(Err(_)) => Err("The request was withdrawn; nothing was drawn.".into()),
        Ok(Ok(a)) if a.ok => Ok(a.text),
        Ok(Ok(a)) => Err(a.text),
    })
}

/// The waiting requests, for a window that opens after one was made.
#[tauri::command]
pub fn diagram_requests(hub: tauri::State<'_, super::changes::ChangeHub>) -> Vec<Request> {
    hub.diagrams.list()
}

/// The window's answer to a request: whether it was drawn, and what was.
#[tauri::command]
pub fn diagram_done(
    hub: tauri::State<'_, super::changes::ChangeHub>,
    id: String,
    ok: bool,
    text: String,
) -> Result<(), String> {
    let text: String = text.chars().take(ANSWER_CHARS).collect();
    hub.diagrams.done(&id, Answer { ok, text })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::{execute, Activity};
    use serde_json::json;

    fn request(id: &str) -> Request {
        Request {
            id: id.into(),
            project_id: "p1".into(),
            tool: "edit_diagram".into(),
            asked_by: "test".into(),
            created_ms: 0,
            args: json!({ "newPage": "Servers" }),
            known: BTreeMap::new(),
        }
    }

    #[test]
    fn an_answer_reaches_the_waiting_call_once_and_the_list_empties() {
        let w = Waits::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        w.report_to(move |l| h.lock().unwrap().push(l.len()));
        let mut rx = w.add(request("dgm-1"));
        assert_eq!(w.list().len(), 1);
        w.done(
            "dgm-1",
            Answer {
                ok: true,
                text: "drawn".into(),
            },
        )
        .unwrap();
        assert_eq!(rx.try_recv().unwrap().text, "drawn");
        assert!(w.list().is_empty());
        // An id that is not waiting is an error, not a second answer.
        assert!(w
            .done(
                "dgm-1",
                Answer {
                    ok: true,
                    text: String::new()
                }
            )
            .is_err());
        assert!(w
            .done(
                "never-made",
                Answer {
                    ok: false,
                    text: String::new()
                }
            )
            .is_err());
        assert_eq!(*heard.lock().unwrap(), vec![1, 0]);
    }

    #[test]
    fn a_dropped_call_withdraws_its_request() {
        let w = Waits::default();
        let _rx = w.add(request("dgm-2"));
        drop(Withdraw {
            waits: &w,
            id: "dgm-2".into(),
        });
        assert!(w.list().is_empty());
        assert_ne!(w.next_id(), w.next_id());
    }

    #[test]
    fn the_arguments_are_held_to_their_limits() {
        let no = |v: Value| checked_edit(&v).unwrap_err();
        assert!(no(json!({})).contains("asked for nothing"));
        assert!(no(json!({ "new_page": "A", "diagram_page": "B" })).contains("not both"));
        assert!(no(json!({ "remove": ["SW1"], "keep_only": ["SW2"] })).contains("not both"));
        assert!(no(json!({ "place": ["SW1", "sw1"] })).contains("twice"));
        assert!(no(json!({ "add": [{ "name": "SRV-1" }, { "name": "srv-1" }] })).contains("twice"));
        assert!(no(json!({ "place": ["SW1"], "add": [{ "name": "SW1" }] }))
            .contains("both place and add"));
        assert!(
            no(json!({ "place": ["SW1"], "remove": ["SW1"] })).contains("both drawn and removed")
        );
        assert!(
            no(json!({ "add": [{ "name": "SRV-1", "kind": "switch" }] })).contains("not a kind")
        );
        assert!(
            no(json!({ "add": [{ "name": "SRV-1", "address": "not-an-address" }] }))
                .contains("not an IP address")
        );
        assert!(
            no(json!({ "add": [{ "name": "SRV-1", "mac": "02:00:5e" }] }))
                .contains("not a MAC address")
        );
        assert!(no(json!({ "add": [{ "name": "SRV\u{7}1" }] })).contains("control character"));
        assert!(no(json!({ "connect": [{ "a": "SW1", "b": "sw1" }] })).contains("both ends"));
        assert!(no(json!({ "new_page": "A", "even_if_last": true })).contains("even_if_last"));
        assert!(no(json!({ "new_page": "A", "arrange": "circle" })).contains("arrange is"));
        assert!(no(json!({ "new_page": "A", "colour": "red" })).contains("do not match its schema"));
        assert!(
            no(json!({ "place": (0..201).map(|i| format!("d{i}")).collect::<Vec<_>>() }))
                .contains("at most 200")
        );
        // What passes is handed on in the window's spelling, the MAC in one.
        let ok = checked_edit(&json!({
            "new_page": " Servers ",
            "place": ["SW1"],
            "add": [{ "name": "SRV-1", "kind": "server", "address": "198.51.100.21", "mac": "0200.5E00.5301" }],
            "connect": [{ "a": "SRV-1", "a_port": "eth0", "b": "SW1", "b_port": "Gi1/0/5" }]
        }))
        .unwrap();
        let v = serde_json::to_value(&ok).unwrap();
        assert_eq!(v["newPage"], "Servers");
        assert_eq!(v["add"][0]["mac"], "02:00:5e:00:53:01");
        assert_eq!(v["connect"][0]["aPort"], "eth0");
        assert_eq!(v["connect"][0]["bPort"], "Gi1/0/5");
        assert_eq!(v["evenIfLast"], false);
        assert!(v.get("diagramPage").is_none());
    }

    fn host<'a>(
        state: &'a crate::commands::AppState,
        hub: Option<&'a crate::mcp::changes::ChangeHub>,
        source: Source,
        emit: &'a (dyn Fn(&Activity) + Send + Sync),
        emit_change: &'a (dyn Fn(&crate::mcp::changes::Change) + Send + Sync),
    ) -> Host<'a> {
        Host {
            state,
            templates: None,
            ssh_port: 22,
            emit,
            changes: hub,
            emit_change,
            source,
            app: None,
        }
    }

    fn chat() -> Source {
        Source::Chat {
            provider: "ollama".into(),
            model: "m".into(),
        }
    }

    /// Answers the first request that appears as the window would.
    async fn window(hub: &crate::mcp::changes::ChangeHub, ok: bool, text: &str) -> Request {
        loop {
            if let Some(r) = hub.diagrams.list().into_iter().next() {
                hub.diagrams
                    .done(
                        &r.id,
                        Answer {
                            ok,
                            text: text.into(),
                        },
                    )
                    .unwrap();
                return r;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    #[test]
    fn the_chat_s_edit_reaches_the_window_with_its_devices_resolved_and_is_recorded() {
        let state = super::super::roundtrip::app_state();
        let hub = crate::mcp::changes::ChangeHub::default();
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let h = host(&state, Some(&hub), chat(), &emit, &emit_change);
        let before = state
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM mcp_audit WHERE tool = 'edit_diagram'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        let (out, seen) = tauri::async_runtime::block_on(async {
            let asked = execute(
                &h,
                "edit_diagram",
                json!({
                    "new_page": "Servers",
                    "place": ["SW1"],
                    "add": [{ "name": "SRV-1", "kind": "server", "address": "198.51.100.21", "mac": "02:00:5e:00:53:01" }],
                    "connect": [{ "a": "SRV-1", "a_port": "eth0", "b": "sw1", "b_port": "Gi1/0/5" }]
                }),
            );
            tokio::join!(asked, window(&hub, true, "Page \"Servers\" (new, now in front): placed 1 device of the project, added 1, drew 1 link."))
        });
        assert!(
            !out.is_error && out.text.contains("placed 1 device"),
            "{}",
            out.text
        );
        assert_eq!(seen.tool, "edit_diagram");
        assert_eq!(seen.project_id, "p1");
        assert!(seen.asked_by.contains("Corelens chat"), "{}", seen.asked_by);
        assert_eq!(seen.args["newPage"], "Servers");
        assert_eq!(seen.args["connect"][0]["bPort"], "Gi1/0/5");
        // Each name of a device of the project, as the read tools resolve it.
        assert_eq!(seen.known.get("SW1").map(String::as_str), Some("n1"));
        assert_eq!(seen.known.get("sw1").map(String::as_str), Some("n1"));
        assert!(!seen.known.contains_key("SRV-1"));
        assert!(hub.diagrams.list().is_empty());
        // Recorded as every tool call is.
        let after = state
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM mcp_audit WHERE tool = 'edit_diagram' AND outcome = 'ok'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        assert_eq!(after, before + 1);
        // And in the ledger, which is not pruned: who asked, every name the
        // call gave, and what the window said it did.
        let ledger = |prefix: &str| -> Vec<(String, String, Value)> {
            let conn = state.db.lock().unwrap();
            crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
                .unwrap()
                .into_iter()
                .filter(|r| r.1.starts_with(prefix))
                .map(|r| (r.1, r.2, r.3))
                .collect()
        };
        let records = ledger("diagram.");
        let kinds: Vec<&str> = records.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(kinds, [REQUESTED, CHANGED]);
        for (_, actor, _) in &records {
            assert!(actor.contains("Corelens chat"), "{actor}");
        }
        assert_eq!(records[0].2["tool"], "edit_diagram");
        assert_eq!(records[0].2["arguments"]["add"][0]["name"], "SRV-1");
        assert_eq!(records[0].2["arguments"]["place"][0], "SW1");
        assert_eq!(records[1].2["request"], records[0].2["request"]);
        assert!(records[1].2["summary"]
            .as_str()
            .unwrap()
            .contains("placed 1 device"));

        // The window says it drew nothing: the call is an error with its words.
        let (out, _) = tauri::async_runtime::block_on(async {
            let asked = execute(&h, "edit_diagram", json!({ "place": ["SW1"] }));
            tokio::join!(
                asked,
                window(
                    &hub,
                    false,
                    "Nothing was drawn. Another project is open in Corelens."
                )
            )
        });
        assert!(
            out.is_error && out.text.contains("Nothing was drawn"),
            "{}",
            out.text
        );
        assert_eq!(ledger("diagram.").last().unwrap().0, NOT_CHANGED);
    }

    #[test]
    fn without_a_window_nothing_waits_and_bad_arguments_never_reach_it() {
        let state = super::super::roundtrip::app_state();
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let h = host(&state, None, chat(), &emit, &emit_change);
        let out = tauri::async_runtime::block_on(execute(
            &h,
            "edit_diagram",
            json!({ "new_page": "Servers" }),
        ));
        assert!(
            out.is_error && out.text.contains("Corelens window, and it is not open"),
            "{}",
            out.text
        );

        let hub = crate::mcp::changes::ChangeHub::default();
        let asked = Arc::new(Mutex::new(0usize));
        let a = asked.clone();
        hub.diagrams.report_to(move |_| *a.lock().unwrap() += 1);
        let h = host(&state, Some(&hub), chat(), &emit, &emit_change);
        let out = tauri::async_runtime::block_on(execute(
            &h,
            "edit_diagram",
            json!({ "remove": ["SW1"], "keep_only": ["RTR1"] }),
        ));
        assert!(
            out.is_error && out.text.contains("not both"),
            "{}",
            out.text
        );
        // A run to draw is looked for before the window is asked.
        let out = tauri::async_runtime::block_on(execute(&h, "draw_discovery", json!({})));
        assert!(
            out.is_error && out.text.contains("Nothing has been discovered"),
            "{}",
            out.text
        );
        let out = tauri::async_runtime::block_on(execute(
            &h,
            "draw_discovery",
            json!({ "only": ["SW1"], "around": ["RTR1"] }),
        ));
        assert!(
            out.is_error && out.text.contains("not both"),
            "{}",
            out.text
        );
        let out = tauri::async_runtime::block_on(execute(
            &h,
            "draw_discovery",
            json!({ "run": "col-nope" }),
        ));
        assert!(
            out.is_error && out.text.contains("no discovery run col-nope"),
            "{}",
            out.text
        );
        assert_eq!(*asked.lock().unwrap(), 0, "the window was never asked");
    }

    #[test]
    fn a_window_that_does_not_answer_is_said_and_the_request_is_withdrawn() {
        let state = super::super::roundtrip::app_state();
        let hub = crate::mcp::changes::ChangeHub::default();
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let h = host(&state, Some(&hub), chat(), &emit, &emit_change);
        let out = tauri::async_runtime::block_on(tool_within(
            &h,
            "p1",
            "edit_diagram",
            &json!({ "new_page": "Servers" }),
            std::time::Duration::from_millis(40),
        ));
        let text = out.result.unwrap_err();
        assert!(text.contains("did not answer within"), "{text}");
        assert!(hub.diagrams.list().is_empty());
    }

    #[test]
    fn view_only_refuses_before_the_window_is_asked() {
        let mut state = super::super::roundtrip::app_state();
        state.licence = Arc::new(crate::licence::Licensing::trial_over());
        let hub = crate::mcp::changes::ChangeHub::default();
        let asked = Arc::new(Mutex::new(0usize));
        let a = asked.clone();
        hub.diagrams.report_to(move |_| *a.lock().unwrap() += 1);
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let h = host(&state, Some(&hub), chat(), &emit, &emit_change);
        for (tool, args) in [
            ("edit_diagram", json!({ "new_page": "Servers" })),
            ("draw_discovery", json!({})),
        ] {
            let out = tauri::async_runtime::block_on(execute(&h, tool, args));
            assert!(
                out.is_error && out.text.contains("trial"),
                "{tool}: {}",
                out.text
            );
        }
        assert_eq!(*asked.lock().unwrap(), 0);
        // Reading the diagram stays open.
        let out = tauri::async_runtime::block_on(execute(&h, "get_diagram", json!({})));
        assert!(!out.is_error && out.text.contains("Core"), "{}", out.text);
    }

    #[test]
    fn over_the_bridge_the_diagram_is_changed_only_once_the_engineer_allows_it() {
        let state = super::super::roundtrip::app_state();
        let hub = crate::mcp::changes::ChangeHub::default();
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let h = host(
            &state,
            Some(&hub),
            Source::Mcp {
                client: Some("a client".into()),
            },
            &emit,
            &emit_change,
        );
        for (tool, args) in [
            ("edit_diagram", json!({ "new_page": "Servers" })),
            ("draw_discovery", json!({})),
        ] {
            let out = tauri::async_runtime::block_on(execute(&h, tool, args));
            assert!(
                out.is_error && out.text.contains("Settings > AI"),
                "{tool}: {}",
                out.text
            );
        }
        assert!(hub.diagrams.list().is_empty());
        // Reading it needs no tick.
        let out = tauri::async_runtime::block_on(execute(
            &h,
            "get_diagram",
            json!({ "diagram_page": "core" }),
        ));
        assert!(
            !out.is_error && out.text.contains("SW1 [n1]"),
            "{}",
            out.text
        );
        crate::db::set_setting(&state.db.lock().unwrap(), MCP_TOOLS_KEY, Some("1")).unwrap();
        let (out, seen) = tauri::async_runtime::block_on(async {
            let asked = execute(&h, "edit_diagram", json!({ "new_page": "Servers" }));
            tokio::join!(
                asked,
                window(&hub, true, "Page \"Servers\" (new, now in front).")
            )
        });
        assert!(!out.is_error, "{}", out.text);
        assert!(seen.asked_by.contains("MCP"), "{}", seen.asked_by);
    }
}
