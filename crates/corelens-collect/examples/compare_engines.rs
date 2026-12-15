//! Compare the two session engines on one device: the same catalog
//! collection run twice, once through the Rust session engine and once
//! through the Python sidecar, and a report of where they differ. A lab
//! harness: kept.
//!
//!     CORELENS_CAPTURE_PASSWORD=… cargo run -p corelens-collect --example compare_engines -- \
//!         --host 192.0.2.10 --user reader [--port 22] [--os cisco_ios] [--enable] [--out <dir>]
//!
//! Each collection is the one the application runs with the form left as
//! it is: the device fingerprinted (or opened as `--os`, a catalog),
//! its capability probes, the catalog's plan, every reply read with the
//! catalog's own parser, over SSH only. Nothing is sent that the plan
//! does not hold, and every command passes the read-only allowlist on its
//! way, as in the application.
//!
//! **One session at a time.** The Rust engine collects first; its session
//! is closed and the engine ended before the sidecar dials. The sidecar's
//! session is held to the host key the first one was shown. **A login the
//! device refuses is not sent again**, by either engine: the harness
//! stops there, so a wrong password costs the account one attempt. A
//! session that did not open for another reason (nothing answered, the
//! login was not completed in time) is still tried through the sidecar,
//! once: an engine that cannot open a session the other can is what this
//! is here to find. The sidecar is started before anything is sent, so a
//! missing interpreter costs the device nothing.
//!
//! The report, on standard output:
//!
//! - for each engine, every session it opened (the fingerprint pass's and
//!   the catalog's), over what, and the SSH algorithms agreed on, names
//!   only; then whether both engines agreed on the same ones;
//! - one line per command, capability probes first and then the plan's
//!   commands: for each engine the status, the reply's size in lines, the
//!   rows read (a probe: the flags it set) and the time taken; and what
//!   differs: `status`, `rows` (`flags`), `text line N` for the first line
//!   of the two replies that differs, or the engine that did not send it
//!   (a command too long for its column stands on the line above its
//!   numbers);
//! - each table's row count for each engine;
//! - `engines agree`, or `engines differ: N commands`.
//!
//! **No reply text is printed**, only line numbers. Replies are compared
//! with configuration secrets and the login's own passwords removed. Two
//! sessions minutes apart see different counters, ages and uptimes, so a
//! difference that lies in digits alone says so (`digits alone`), and the
//! line before the verdict counts those apart. Lines shaped like the
//! prompt are no difference: the sidecar takes every such line out of a
//! reply, the Rust engine only the one at the end.
//!
//! Progress goes to standard error, command names only, and so do the
//! last lines of a session's log when it stopped early. Nothing is
//! written to disk unless `--out` is given. Then `<dir>/report.txt` is the
//! report, `<dir>/rust/<host>/<command>.txt` and
//! `<dir>/sidecar/<host>/<command>.txt` are each engine's replies and
//! `<dir>/rust.log` and `<dir>/sidecar.log` their logs, every one
//! scrubbed of configuration secrets and of the login's own passwords:
//! these files are meant to be compared by hand and shared.
//!
//! The password comes from `CORELENS_CAPTURE_PASSWORD` (and
//! `CORELENS_CAPTURE_ENABLE` with `--enable`), never from an argument, so
//! it is not in a shell history. The sidecar is found the way the app
//! finds it in development: `sidecar/.venv`, or `CORELENS_SIDECAR_PYTHON`
//! (with `CORELENS_SIDECAR_DIR`); `CORELENS_CATALOG_DIR` and
//! `CORELENS_TEMPLATES_DIR` name an installed tree instead of the
//! repository's.
//!
//! It ends with 0 when the engines agree, 1 when they differ, 2 when it
//! could not start (arguments, no password, no sidecar, an `--out` that
//! cannot be made) or could not write what it found, and 3 when nothing
//! was compared: the login was refused, or neither engine read anything
//! from the device.
//!
//! Without a device, against the fake switch beside it:
//!
//!     cargo run -p corelens-collect --example fake_switch 2222 &
//!     CORELENS_CAPTURE_PASSWORD=correct-horse-fixture cargo run -p corelens-collect \
//!         --example compare_engines -- --host 127.0.0.1 --port 2222 --user reader

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::engine::{EngineLocation, Kind};
use corelens_collect::run::{
    collect_device, DeviceRun, RunEvent, RunOptions, RunSink, Target, Transport, ViaHop, PROBE_MS,
};
use corelens_collect::rust_session::text::same_but_for_prompt_lines;
use corelens_collect::rust_session::{prompt_pattern, Patterns};
use corelens_collect::scrub::scrub;
use corelens_collect::session::{Allowed, CollectorSession, StartSession};
use corelens_collect::sidecar::{Auth, Reply, SidecarError, SidecarLocation};
use corelens_collect::tables::{across_commands, rows_for_step, rows_of, Normalised};
use fancy_regex::Regex;
use serde_json::Value;

const USAGE: &str = "usage: compare_engines --host <addr> --user <name> [--port 22] [--os <catalog>] [--enable] [--out <dir>]\n       the password comes from CORELENS_CAPTURE_PASSWORD (and CORELENS_CAPTURE_ENABLE with --enable)";

/// The engines agree.
const AGREE: i32 = 0;
/// The engines differ.
const DIFFER: i32 = 1;
/// The harness could not start.
const NOT_STARTED: i32 = 2;
/// Nothing was compared.
const NOT_COMPARED: i32 = 3;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn slug(command: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in command.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '.' {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// What the command line asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    host: String,
    user: String,
    port: u16,
    os: Option<String>,
    enable: bool,
    out: Option<PathBuf>,
}

/// The command line read, or what is wrong with it. Only the named
/// options are taken: there is no option a password could be given in.
fn asked(args: &[String]) -> Result<Asked, String> {
    let mut values: HashMap<&str, String> = HashMap::new();
    let mut enable = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--enable" => enable = true,
            name @ ("--host" | "--user" | "--port" | "--os" | "--out") => {
                i += 1;
                let value = args.get(i).ok_or_else(|| format!("{name} needs a value"))?;
                values.insert(name, value.clone());
            }
            other => {
                return Err(format!(
                    "{other:?} is not an option; a password is never an argument"
                ))
            }
        }
        i += 1;
    }
    let port = match values.get("--port") {
        Some(p) => p
            .parse()
            .map_err(|_| format!("--port {p:?} is not a port"))?,
        None => 22,
    };
    Ok(Asked {
        host: values.remove("--host").ok_or("--host is missing")?,
        user: values.remove("--user").ok_or("--user is missing")?,
        port,
        os: values.remove("--os"),
        enable,
        out: values.remove("--out").map(PathBuf::from),
    })
}

/// `text` with configuration secrets removed, and each of `secrets` (the
/// login's own passwords) wherever a device echoed one.
fn masked(text: &str, secrets: &[String]) -> String {
    // The passwords first, in the text as the device sent it: a line the
    // scrub rewrites would no longer hold one whole.
    let mut out = text.to_string();
    for secret in secrets.iter().filter(|s| s.len() >= 3) {
        out = out.replace(secret.as_str(), "<removed-by-corelens>");
    }
    scrub(&out)
}

/// What one attempt to open a session came back with. Holds no reply text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Opening {
    /// The session asked for: `generic` for the fingerprint pass, a catalog's otherwise.
    os: String,
    /// `ssh`, `ssh_legacy` (the older algorithms offered as well) or `telnet`.
    over: String,
    status: String,
    /// The algorithms the SSH session agreed on, names only, where the engine said.
    algorithms: Option<String>,
}

/// A session engine with every attempt to open a session written down,
/// and a refused login never sent again: once an open is answered `auth`,
/// each later one is answered the same without reaching the engine.
struct Watched<S> {
    engine: S,
    openings: Vec<Opening>,
    refused: Option<Reply>,
}

impl<S> Watched<S> {
    fn new(engine: S) -> Watched<S> {
        Watched {
            engine,
            openings: Vec::new(),
            refused: None,
        }
    }
}

impl<S: CollectorSession> CollectorSession for Watched<S> {
    async fn open(
        &mut self,
        session: &str,
        host: &str,
        port: u16,
        os: &str,
        auth: &Auth,
        session_spec: &Value,
        connect_ms: u64,
        auth_ms: u64,
        known_host_key: Option<&str>,
        transport: &str,
        via: &[ViaHop],
    ) -> Result<Reply, SidecarError> {
        if let Some(refused) = &self.refused {
            return Ok(refused.clone());
        }
        let reply = self
            .engine
            .open(
                session,
                host,
                port,
                os,
                auth,
                session_spec,
                connect_ms,
                auth_ms,
                known_host_key,
                transport,
                via,
            )
            .await?;
        self.openings.push(Opening {
            os: os.to_string(),
            over: transport.to_string(),
            status: reply.status.clone(),
            algorithms: reply
                .extra
                .get("ssh_algorithms")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
        if reply.status == "auth" {
            self.refused = Some(reply.clone());
        }
        Ok(reply)
    }

    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SidecarError> {
        self.engine
            .run(session, cmd, parser, also, timeout_ms)
            .await
    }

    async fn switch(
        &mut self,
        session: &str,
        kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SidecarError> {
        self.engine.switch(session, kind, name).await
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SidecarError> {
        self.engine.close(session).await
    }

    async fn quit(self) {
        self.engine.quit().await;
    }
}

/// Progress on standard error: which engine, the status, the command.
/// Never a reply.
struct Progress(&'static str);

impl RunSink for Progress {
    fn event(&self, ev: RunEvent<'_>) {
        let engine = self.0;
        match ev {
            RunEvent::Identified(id) => eprintln!("{engine:<8} identified as {}", id.os),
            RunEvent::Probe(p) => eprintln!("{engine:<8} {:<12} {}", p.outcome.status, p.cmd),
            RunEvent::Step(s) => eprintln!("{engine:<8} {:<12} {}", s.outcome.status, s.step.cmd),
            RunEvent::Planned(p) => eprintln!("{engine:<8} {} commands planned", p.steps.len()),
            RunEvent::Log(_) | RunEvent::Retrying { .. } => {}
        }
    }
}

/// One engine's collection of the device.
struct Side {
    kind: Kind,
    run: DeviceRun,
    openings: Vec<Opening>,
}

impl Side {
    /// Whether the device refused the login.
    fn login_refused(&self) -> bool {
        self.run.failure.as_deref() == Some("auth")
            || self.openings.iter().any(|o| o.status == "auth")
    }

    /// The algorithms its last session agreed on.
    fn algorithms(&self) -> Option<&str> {
        self.openings
            .iter()
            .rev()
            .find(|o| o.status == "ok")
            .and_then(|o| o.algorithms.as_deref())
    }

    /// Whether anything was asked of the device.
    fn collected(&self) -> bool {
        self.run.plan.is_some() || !self.run.probes.is_empty() || !self.run.results.is_empty()
    }

    /// What the report says of its sessions and how the collection ended.
    fn session_lines(&self) -> Vec<String> {
        let name = self.kind.name();
        let mut out: Vec<String> = self
            .openings
            .iter()
            .map(|o| {
                let agreed = o
                    .algorithms
                    .as_deref()
                    .map(|a| format!("; {a}"))
                    .unwrap_or_default();
                if o.status == "ok" {
                    format!("{name:<8} {} session opened over {}{agreed}", o.os, o.over)
                } else {
                    format!(
                        "{name:<8} {} session not opened over {}: {}{agreed}",
                        o.os, o.over, o.status
                    )
                }
            })
            .collect();
        if self.openings.is_empty() {
            out.push(format!("{name:<8} no session was opened"));
        }
        if let Some(os) = &self.run.os {
            out.push(format!(
                "{name:<8} collected as {os}: {} probes, {} of {} planned commands sent",
                self.run.probes.len(),
                self.run.results.len(),
                self.run.plan.as_ref().map_or(0, |p| p.steps.len()),
            ));
        }
        if let Some(failure) = &self.run.failure {
            out.push(format!("{name:<8} stopped early: {failure}"));
        }
        out
    }
}

/// One engine's answer to one command as the report counts it. `raw` is
/// kept to be compared and, with `--out`, written scrubbed; it is never
/// printed.
#[derive(Debug, Clone, Default, PartialEq)]
struct Cell {
    /// The command as this engine sent it: a step's other form, where
    /// the first read to nothing.
    cmd: String,
    status: String,
    /// The rows read, as the application's command log counts them; for
    /// a capability probe, the flags it set.
    rows: usize,
    flags: Vec<String>,
    ms: u64,
    raw: String,
}

/// One line of the report: a command, and each engine's answer where it sent it.
#[derive(Debug, Clone, Default)]
struct Line {
    label: String,
    probe: bool,
    rust: Option<Cell>,
    sidecar: Option<Cell>,
}

/// The first line, from 1, at which two replies differ, and whether they
/// differ in digits alone (counters, ages, uptimes): the same number of
/// lines, each the same once every run of digits is read as one.
fn first_differing_line(a: &str, b: &str) -> Option<(usize, bool)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let first = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i))?;
    let digits_alone = a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(x, y)| without_digits(x) == without_digits(y));
    Some((first + 1, digits_alone))
}

/// `line` with every run of digits read as a single `0`.
fn without_digits(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_digits = false;
    for c in line.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('0');
            }
            in_digits = true;
        } else {
            out.push(c);
            in_digits = false;
        }
    }
    out
}

/// How the two engines' answers to one command differ.
#[derive(Debug, Default, PartialEq, Eq)]
struct Differs {
    /// The engine that did not send it, where only one did.
    not_sent_by: Option<Kind>,
    /// One engine was answered in the command's other form.
    form: bool,
    status: bool,
    rows: bool,
    /// The first differing line of the reply, and whether the replies
    /// differ in digits alone.
    text: Option<(usize, bool)>,
}

impl Differs {
    fn any(&self) -> bool {
        self.not_sent_by.is_some() || self.form || self.status || self.rows || self.text.is_some()
    }

    /// What the report's last column says. Line numbers, never text.
    fn mark(&self, probe: bool) -> String {
        let mut parts: Vec<String> = Vec::new();
        match self.not_sent_by {
            Some(Kind::Rust) => parts.push("not sent by the Rust engine".into()),
            Some(Kind::Sidecar) => parts.push("not sent by the sidecar".into()),
            None => {}
        }
        if self.form {
            parts.push("another form of the command".into());
        }
        if self.status {
            parts.push("status".into());
        }
        if self.rows {
            parts.push(if probe { "flags" } else { "rows" }.into());
        }
        if let Some((line, digits_alone)) = self.text {
            parts.push(if digits_alone {
                format!("text line {line} (digits alone)")
            } else {
                format!("text line {line}")
            });
        }
        parts.join(", ")
    }
}

/// Compare one command's two answers. The replies are compared with their
/// secrets removed; replies that differ only in lines shaped like the
/// session's `prompt` are the same reply.
fn differs(
    rust: Option<&Cell>,
    sidecar: Option<&Cell>,
    prompt: Option<&Regex>,
    secrets: &[String],
) -> Differs {
    let (a, b) = match (rust, sidecar) {
        (None, None) => return Differs::default(),
        (None, Some(_)) => {
            return Differs {
                not_sent_by: Some(Kind::Rust),
                ..Default::default()
            }
        }
        (Some(_), None) => {
            return Differs {
                not_sent_by: Some(Kind::Sidecar),
                ..Default::default()
            }
        }
        (Some(a), Some(b)) => (a, b),
    };
    let prompt_lines_only = prompt.is_some_and(|p| {
        same_but_for_prompt_lines(&a.raw, &b.raw, p) || same_but_for_prompt_lines(&b.raw, &a.raw, p)
    });
    Differs {
        not_sent_by: None,
        form: a.cmd != b.cmd,
        status: a.status != b.status,
        rows: a.rows != b.rows || a.flags != b.flags,
        text: if prompt_lines_only {
            None
        } else {
            first_differing_line(&masked(&a.raw, secrets), &masked(&b.raw, secrets))
        },
    }
}

/// Every command either engine planned or sent, once: the capability
/// probes, then the plan's commands in the order the Rust engine's plan
/// has them, then whatever only the sidecar's holds. A step is the same
/// step in both collections by its catalog id and the context it ran in,
/// whichever form of its command answered.
fn lines_of(rust: &DeviceRun, sidecar: &DeviceRun) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut place = |lines: &mut Vec<Line>, key: String, label: String, probe: bool| -> usize {
        *at.entry(key).or_insert_with(|| {
            lines.push(Line {
                label,
                probe,
                ..Default::default()
            });
            lines.len() - 1
        })
    };
    let step_key = |s: &corelens_catalog::Step| {
        let (kind, name) = s.context.clone().unwrap_or_default();
        format!("step\u{0}{}\u{0}{kind}\u{0}{name}", s.id)
    };
    let step_label = |s: &corelens_catalog::Step| match &s.context {
        Some((kind, name)) if !s.cmd.contains(name.as_str()) => {
            format!("{} [{kind} {name}]", s.cmd)
        }
        _ => s.cmd.clone(),
    };
    for (kind, run) in [(Kind::Rust, rust), (Kind::Sidecar, sidecar)] {
        for p in &run.probes {
            let i = place(
                &mut lines,
                format!("probe\u{0}{}", p.id),
                format!("probe: {}", p.cmd),
                true,
            );
            let cell = Cell {
                cmd: p.cmd.clone(),
                status: p.outcome.status.clone(),
                rows: p.flags_set.len(),
                flags: p.flags_set.clone(),
                ms: p.outcome.duration_ms,
                raw: p.outcome.raw.clone(),
            };
            match kind {
                Kind::Rust => lines[i].rust = Some(cell),
                Kind::Sidecar => lines[i].sidecar = Some(cell),
            }
        }
    }
    for run in [rust, sidecar] {
        for s in run.plan.iter().flat_map(|p| &p.steps) {
            place(&mut lines, step_key(s), step_label(s), false);
        }
    }
    for (kind, run) in [(Kind::Rust, rust), (Kind::Sidecar, sidecar)] {
        for r in &run.results {
            let i = place(&mut lines, step_key(&r.step), step_label(&r.step), false);
            let cell = Cell {
                cmd: r.step.cmd.clone(),
                status: r.outcome.status.clone(),
                rows: if r.outcome.status == "ok" {
                    rows_of(&r.step.parser, &r.outcome).len()
                } else {
                    0
                },
                flags: Vec::new(),
                ms: r.outcome.duration_ms,
                raw: r.outcome.raw.clone(),
            };
            match kind {
                Kind::Rust => lines[i].rust = Some(cell),
                Kind::Sidecar => lines[i].sidecar = Some(cell),
            }
        }
    }
    lines
}

/// How many rows a collection put in each table, counted the way the
/// application stores them: each step's rows into the tables it feeds,
/// joined across commands.
fn table_totals(run: &DeviceRun) -> BTreeMap<String, usize> {
    let mut stored: Vec<(String, Normalised)> = Vec::new();
    for r in run.results.iter().filter(|r| r.outcome.status == "ok") {
        let rows = rows_of(&r.step.parser, &r.outcome);
        stored.extend(
            rows_for_step(&r.step, &rows)
                .into_iter()
                .map(|n| (r.step.id.clone(), n)),
        );
    }
    across_commands(&mut stored, |s| s.as_str());
    let mut totals = BTreeMap::new();
    for (_, n) in stored {
        *totals.entry(n.table).or_insert(0) += 1;
    }
    totals
}

/// The comparison: what to print, and how it ended.
struct Report {
    lines: Vec<String>,
    /// 0 when the engines agree, 1 when they differ, 3 when nothing was compared.
    code: i32,
}

/// The widest the report's command column grows.
const LABEL_COLUMN: usize = 48;

/// One engine's half of a report line.
fn half(cell: Option<&Cell>) -> String {
    match cell {
        Some(c) => format!(
            "{:<12} {:>6} {:>5} {:>8}",
            c.status,
            c.raw.lines().count(),
            c.rows,
            c.ms
        ),
        None => format!("{:<12} {:>6} {:>5} {:>8}", "-", "", "", ""),
    }
}

/// The whole report of two collections of `host`. `prompt` is the
/// session's prompt pattern; `secrets` the login's own passwords.
fn report(
    host: &str,
    rust: &Side,
    sidecar: &Side,
    prompt: Option<&Regex>,
    secrets: &[String],
) -> Report {
    let mut out: Vec<String> = vec![format!(
        "{host}: the Rust session engine, then the Python sidecar, one session at a time"
    )];
    out.extend(rust.session_lines());
    out.extend(sidecar.session_lines());
    match (rust.algorithms(), sidecar.algorithms()) {
        (Some(a), Some(b)) if a == b => {
            out.push("SSH algorithms: both engines agreed with the device on the same".into())
        }
        (Some(_), Some(_)) => {
            out.push("SSH algorithms: the engines agreed with the device on different ones".into())
        }
        _ => {}
    }
    if !rust.collected() && !sidecar.collected() {
        out.push("nothing was compared: neither engine read anything from the device".into());
        return Report {
            lines: out,
            code: NOT_COMPARED,
        };
    }
    // What differs between the sessions themselves, whatever the commands say.
    let mut sessions: Vec<&str> = Vec::new();
    if rust.run.os != sidecar.run.os {
        sessions.push("the catalog the device was collected as");
    }
    if rust.run.failure != sidecar.run.failure {
        sessions.push("how the collection ended");
    }
    if rust.run.contexts != sidecar.run.contexts {
        sessions.push("the contexts found");
    }
    if !sessions.is_empty() {
        out.push(format!("the sessions differ in {}", sessions.join(", ")));
    }

    let lines = lines_of(&rust.run, &sidecar.run);
    // A command longer than the column stands on a line of its own,
    // whole, above its numbers.
    let width = lines
        .iter()
        .map(|l| l.label.chars().count())
        .max()
        .unwrap_or(0)
        .clamp("command".len(), LABEL_COLUMN);
    out.push(String::new());
    out.push(format!(
        "{:<width$}  {:<34}  {:<34}  differs",
        "", "rust", "sidecar"
    ));
    let columns = format!("{:<12} {:>6} {:>5} {:>8}", "status", "lines", "rows", "ms");
    out.push(format!("{:<width$}  {columns}  {columns}", "command"));
    // Every command that differs, and each counted once by what differs
    // first: sent by one engine only, status, rows, text.
    let mut differing = 0;
    let (mut one_engine, mut status, mut rows, mut text, mut digits) = (0, 0, 0, 0, 0);
    for line in &lines {
        let d = differs(line.rust.as_ref(), line.sidecar.as_ref(), prompt, secrets);
        differing += usize::from(d.any());
        if d.not_sent_by.is_some() {
            one_engine += 1;
        } else if d.status || d.form {
            status += 1;
        } else if d.rows {
            rows += 1;
        } else if let Some((_, digits_alone)) = d.text {
            text += 1;
            digits += usize::from(digits_alone);
        }
        let label = if line.label.chars().count() > width {
            out.push(line.label.clone());
            ""
        } else {
            line.label.as_str()
        };
        out.push(
            format!(
                "{label:<width$}  {}  {}  {}",
                half(line.rust.as_ref()),
                half(line.sidecar.as_ref()),
                d.mark(line.probe)
            )
            .trim_end()
            .to_string(),
        );
    }

    out.push(String::new());
    out.push(format!("{:<24} {:>8} {:>8}", "table", "rust", "sidecar"));
    let (ours, theirs) = (table_totals(&rust.run), table_totals(&sidecar.run));
    let names: std::collections::BTreeSet<&String> = ours.keys().chain(theirs.keys()).collect();
    for name in names {
        let (a, b) = (
            ours.get(name).copied().unwrap_or(0),
            theirs.get(name).copied().unwrap_or(0),
        );
        out.push(
            format!(
                "{name:<24} {a:>8} {b:>8}  {}",
                if a == b { "" } else { "differs" }
            )
            .trim_end()
            .to_string(),
        );
    }

    out.push(String::new());
    if differing > 0 {
        out.push(format!(
            "of {} commands: {one_engine} sent by one engine only, {status} differ in status, {rows} in rows, {text} in reply text alone ({digits} of those in digits alone)",
            lines.len()
        ));
    }
    let agree = differing == 0 && sessions.is_empty();
    out.push(if agree {
        "engines agree".to_string()
    } else {
        format!("engines differ: {differing} commands")
    });
    Report {
        lines: out,
        code: if agree { AGREE } else { DIFFER },
    }
}

/// Write the report, each engine's replies and each engine's log under
/// `out`, every reply and log line scrubbed. How many files were written.
fn write_out(
    out: &Path,
    host: &str,
    report: &[String],
    sides: [&Side; 2],
    secrets: &[String],
) -> std::io::Result<usize> {
    std::fs::create_dir_all(out)?;
    std::fs::write(out.join("report.txt"), report.join("\n") + "\n")?;
    let mut written = 1;
    for side in sides {
        let name = side.kind.name();
        std::fs::write(
            out.join(format!("{name}.log")),
            masked(&(side.run.log.join("\n") + "\n"), secrets),
        )?;
        written += 1;
        let dir = out.join(name).join(host.replace(['/', '\\', ':'], "-"));
        std::fs::create_dir_all(&dir)?;
        for p in &side.run.probes {
            std::fs::write(
                dir.join(format!("{}.txt", slug(&p.cmd))),
                masked(&p.outcome.raw, secrets),
            )?;
            written += 1;
        }
        for r in &side.run.results {
            // The same command in several contexts is a file per context.
            let file = match &r.step.context {
                Some((kind, context)) if !r.step.cmd.contains(context.as_str()) => {
                    format!(
                        "{}.{}.txt",
                        slug(&r.step.cmd),
                        slug(&format!("{kind} {context}"))
                    )
                }
                _ => format!("{}.txt", slug(&r.step.cmd)),
            };
            std::fs::write(dir.join(file), masked(&r.outcome.raw, secrets))?;
            written += 1;
        }
    }
    Ok(written)
}

/// The run options the application's form gives when it is left as it
/// is: its waits, every command of the plan, the Rust template engine
/// reading a catalog that asks for it, no retries, and a first run's
/// memory (nothing known unsupported, no OS remembered).
fn options_of_the_form(templates: &Path) -> RunOptions {
    RunOptions {
        connect_ms: 8_000,
        auth_ms: 20_000,
        probe_ms: PROBE_MS,
        engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(templates))),
        ..RunOptions::default()
    }
}

/// One collection of the device through `engine`, which is ended before
/// this returns: its session is closed and nothing of it is left open.
async fn collect_through<S: CollectorSession>(
    kind: Kind,
    engine: S,
    catalogs: &[Catalog],
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
) -> Side {
    let mut watched = Watched::new(engine);
    let run = collect_device(
        &mut watched,
        catalogs,
        target,
        auth,
        options,
        &Progress(kind.name()),
    )
    .await;
    let openings = std::mem::take(&mut watched.openings);
    watched.quit().await;
    Side {
        kind,
        run,
        openings,
    }
}

/// The last lines of a collection that stopped early, on standard error.
fn say_why(side: &Side, secrets: &[String]) {
    if side.run.failure.is_none() {
        return;
    }
    let from = side.run.log.len().saturating_sub(6);
    for line in &side.run.log[from..] {
        if !line.trim().is_empty() {
            eprintln!("{:<8} log: {}", side.kind.name(), masked(line, secrets));
        }
    }
}

/// The session's prompt pattern for the catalog a collection ended as.
fn prompt_of(catalogs: &[Catalog], run: &DeviceRun, hint: Option<&str>) -> Option<Arc<Regex>> {
    let os = run.os.as_deref()?;
    let catalog = catalogs.iter().find(|c| c.os == os)?;
    let (_, spec) = match (run.version_text.is_empty(), hint) {
        (true, Some(hint)) => catalog.session_spec_as(hint),
        _ => catalog.session_spec_for(&run.version_text),
    };
    Patterns::default().get("mi", &prompt_pattern(&spec)).ok()
}

async fn compare(asked: Asked, auth: Auth) -> i32 {
    // An installed tree can be named instead of the repository's.
    let catalog_dir = std::env::var("CORELENS_CATALOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo().join("resources/catalog"));
    let catalogs = match load_dir(&catalog_dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "the catalogs under {} do not load: {e}",
                catalog_dir.display()
            );
            return NOT_STARTED;
        }
    };
    if let Some(os) = &asked.os {
        if !catalogs.iter().any(|c| c.answers_to(os)) {
            eprintln!("no catalog named {os}");
            return NOT_STARTED;
        }
    }
    let templates = std::env::var("CORELENS_TEMPLATES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo().join("resources/templates/ntc"));
    let location = match std::env::var("CORELENS_SIDECAR_PYTHON") {
        Ok(python) => SidecarLocation {
            python: PathBuf::from(python),
            cwd: std::env::var("CORELENS_SIDECAR_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|_| repo().join("sidecar")),
            templates_dir: templates.clone(),
        },
        Err(_) => {
            let venv = repo().join("sidecar/.venv/bin/python");
            if !venv.exists() {
                eprintln!("no sidecar: make sidecar/.venv (sidecar/README.md) or set CORELENS_SIDECAR_PYTHON");
                return NOT_STARTED;
            }
            SidecarLocation {
                python: venv,
                cwd: repo().join("sidecar"),
                templates_dir: templates.clone(),
            }
        }
    };
    // Before anything is sent: a folder that cannot be made is found now,
    // not after two collections.
    if let Some(out) = &asked.out {
        if let Err(e) = std::fs::create_dir_all(out) {
            eprintln!("{} cannot be made: {e}", out.display());
            return NOT_STARTED;
        }
    }
    let options = options_of_the_form(&templates);
    let secrets: Vec<String> = [Some(auth.password.clone()), auth.enable.clone()]
        .into_iter()
        .flatten()
        .collect();

    // Both engines before any login: every OS on the sidecar, which starts
    // its process and proves it answers; and every OS on the Rust engine.
    let sidecar_engine = match EngineLocation::choosing(location.clone(), false)
        .start()
        .await
    {
        Ok(engine) => engine,
        Err(why) => {
            eprintln!(
                "the sidecar did not start, so nothing was sent to {}: {why}",
                asked.host
            );
            return NOT_STARTED;
        }
    };
    let rust_engine = match EngineLocation::choosing(location, true).start().await {
        Ok(engine) => engine,
        Err(why) => {
            eprintln!(
                "the Rust session engine did not start, so nothing was sent to {}: {why}",
                asked.host
            );
            sidecar_engine.quit().await;
            return NOT_STARTED;
        }
    };

    // First contact is trusted here, as `ssh` does; SSH only, so the login
    // never goes over telnet.
    let target = Target {
        host: asked.host.clone(),
        port: asked.port,
        os_hint: asked.os.clone(),
        role_override: None,
        known_host_key: None,
        transport: Transport::Ssh,
        via: Vec::new(),
    };
    let rust = collect_through(Kind::Rust, rust_engine, &catalogs, &target, &auth, &options).await;
    say_why(&rust, &secrets);
    if rust.login_refused() {
        sidecar_engine.quit().await;
        for line in rust.session_lines() {
            println!("{line}");
        }
        println!(
            "{} refused the login: it was not sent again, and nothing was compared",
            asked.host
        );
        return NOT_COMPARED;
    }
    if let Some(key) = &rust.run.host_key {
        eprintln!("{}: host key {key}", asked.host);
    }
    // The sidecar's session is held to the key the first one was shown.
    let again = Target {
        known_host_key: rust.run.host_key.clone(),
        ..target
    };
    let sidecar = collect_through(
        Kind::Sidecar,
        sidecar_engine,
        &catalogs,
        &again,
        &auth,
        &options,
    )
    .await;
    say_why(&sidecar, &secrets);

    let prompt = prompt_of(&catalogs, &rust.run, asked.os.as_deref())
        .or_else(|| prompt_of(&catalogs, &sidecar.run, asked.os.as_deref()));
    let found = report(&asked.host, &rust, &sidecar, prompt.as_deref(), &secrets);
    for line in &found.lines {
        println!("{line}");
    }
    if let Some(out) = &asked.out {
        match write_out(out, &asked.host, &found.lines, [&rust, &sidecar], &secrets) {
            Ok(n) => eprintln!("{n} files under {}", out.display()),
            Err(e) => {
                eprintln!("could not write under {}: {e}", out.display());
                return NOT_STARTED;
            }
        }
    }
    found.code
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let asked = match asked(&args) {
        Ok(a) => a,
        Err(why) => {
            eprintln!("{why}\n{USAGE}");
            std::process::exit(NOT_STARTED);
        }
    };
    let Ok(password) = std::env::var("CORELENS_CAPTURE_PASSWORD") else {
        eprintln!("set CORELENS_CAPTURE_PASSWORD (and CORELENS_CAPTURE_ENABLE with --enable); a password is never an argument");
        std::process::exit(NOT_STARTED);
    };
    let auth = Auth {
        username: asked.user.clone(),
        password,
        enable: if asked.enable {
            std::env::var("CORELENS_CAPTURE_ENABLE").ok()
        } else {
            None
        },
        private_key: None,
    };
    let code = compare(asked, auth).await;
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn cell(status: &str, rows: usize, raw: &str) -> Cell {
        Cell {
            cmd: "show ip arp".into(),
            status: status.into(),
            rows,
            raw: raw.into(),
            ..Default::default()
        }
    }

    /// The named options and nothing else: a word that is not one of them
    /// is refused, so a password cannot be passed as an argument.
    #[test]
    fn only_the_named_options_are_taken() {
        let a = asked(&args(&[
            "--host",
            "192.0.2.10",
            "--user",
            "reader",
            "--port",
            "2222",
            "--os",
            "cisco_ios",
            "--out",
            "kept",
        ]))
        .unwrap();
        assert_eq!(
            (a.host.as_str(), a.user.as_str(), a.port, a.os.as_deref()),
            ("192.0.2.10", "reader", 2222, Some("cisco_ios"))
        );
        assert_eq!((a.enable, a.out), (false, Some(PathBuf::from("kept"))));
        let plain = asked(&args(&["--host", "192.0.2.10", "--user", "reader"])).unwrap();
        assert_eq!((plain.port, plain.os, plain.out), (22, None, None));
        for refused in [
            &[
                "--host",
                "192.0.2.10",
                "--user",
                "reader",
                "--password",
                "not-a-real-secret",
            ][..],
            &["--host", "192.0.2.10", "--user", "reader", "show version"][..],
            &["--user", "reader"][..],
            &["--host", "192.0.2.10"][..],
            &["--host", "192.0.2.10", "--user", "reader", "--port", "ssh"][..],
            &["--host", "192.0.2.10", "--user"][..],
        ] {
            assert!(asked(&args(refused)).is_err(), "{refused:?}");
        }
    }

    /// The first differing line is counted from 1; a line one reply lacks
    /// is a difference at that line; replies that differ only in numbers
    /// say so, and a changed word or line count is not that.
    #[test]
    fn the_first_differing_line_is_numbered_and_digits_are_told_apart() {
        assert_eq!(first_differing_line("A\nB\n", "A\nB\n"), None);
        assert_eq!(first_differing_line("A\r\nB\r\n", "A\nB\n"), None);
        assert_eq!(
            first_differing_line(
                "up 3 weeks\nin 100 packets\n",
                "up 3 weeks\nin 2417 packets\n"
            ),
            Some((2, true))
        );
        assert_eq!(
            first_differing_line("port 1 up\nport 2 up\n", "port 1 up\nport 2 down\n"),
            Some((2, false))
        );
        assert_eq!(first_differing_line("A\nB\nC", "A\nB"), Some((3, false)));
        assert_eq!(first_differing_line("", "A"), Some((1, false)));
        // A number that appears where there was none is not digits alone.
        assert_eq!(first_differing_line("age -", "age 4"), Some((1, false)));
    }

    /// Each kind of difference is named, a command only one engine sent is
    /// that and nothing else, and the mark holds no reply text.
    #[test]
    fn what_differs_is_named_without_the_reply() {
        let a = cell(
            "ok",
            2,
            "Internet 192.0.2.1 0 0000.0000.0001\nInternet 192.0.2.10 - 0000.0000.0010\n",
        );
        assert_eq!(differs(Some(&a), Some(&a), None, &[]), Differs::default());
        assert!(!differs(None, None, None, &[]).any());
        let more = cell(
            "ok",
            3,
            "Internet 192.0.2.1 0 0000.0000.0001\nInternet 192.0.2.10 - 0000.0000.0010\nInternet 192.0.2.77 5 0000.0000.0077\n",
        );
        let d = differs(Some(&a), Some(&more), None, &[]);
        assert_eq!(d.mark(false), "rows, text line 3");
        assert!(!d.mark(false).contains("192.0.2"), "{}", d.mark(false));
        let refused = cell(
            "unsupported",
            0,
            "% Invalid input detected at '^' marker.\n",
        );
        assert_eq!(
            differs(Some(&a), Some(&refused), None, &[]).mark(false),
            "status, rows, text line 1"
        );
        assert_eq!(
            differs(Some(&a), None, None, &[]).mark(false),
            "not sent by the sidecar"
        );
        assert_eq!(
            differs(None, Some(&a), None, &[]).mark(false),
            "not sent by the Rust engine"
        );
        let flags = Cell {
            flags: vec!["ospf".into()],
            rows: 1,
            ..a.clone()
        };
        let other = Cell {
            flags: vec!["bgp".into()],
            rows: 1,
            ..a.clone()
        };
        assert_eq!(
            differs(Some(&flags), Some(&other), None, &[]).mark(true),
            "flags"
        );
        let form = Cell {
            cmd: "show arp".into(),
            ..a.clone()
        };
        assert_eq!(
            differs(Some(&a), Some(&form), None, &[]).mark(false),
            "another form of the command"
        );
    }

    /// A reply that differs only where a secret stood, or only in lines
    /// shaped like the prompt, is the same reply.
    #[test]
    fn secrets_and_prompt_lines_are_no_difference() {
        let secrets = vec!["fixture-word-4411".to_string()];
        let a = cell(
            "ok",
            0,
            "hostname SW-FAKE\nenable secret 5 $1$FAKE$onehash\n",
        );
        let b = cell(
            "ok",
            0,
            "hostname SW-FAKE\nenable secret 5 $1$FAKE$another\n",
        );
        assert_eq!(
            differs(Some(&a), Some(&b), None, &secrets),
            Differs::default()
        );
        let echoed = cell("ok", 0, "login fixture-word-4411 seen\n");
        let hidden = cell("ok", 0, "login <removed-by-corelens> seen\n");
        assert_eq!(
            differs(Some(&echoed), Some(&hidden), None, &secrets),
            Differs::default()
        );
        let prompt = Patterns::default().get("mi", r"^[\w.-]+[>#]\s*$").unwrap();
        let kept = cell("ok", 0, "banner\nSW-FAKE#\nline after");
        let dropped = cell("ok", 0, "banner\n\nline after");
        assert!(differs(Some(&kept), Some(&dropped), None, &[]).any());
        assert_eq!(
            differs(Some(&kept), Some(&dropped), Some(&prompt), &[]),
            Differs::default()
        );
        assert_eq!(
            differs(Some(&dropped), Some(&kept), Some(&prompt), &[]),
            Differs::default()
        );
    }

    /// An engine that refuses every login, and counts how many reached it.
    struct Refusing(Arc<AtomicUsize>);

    impl CollectorSession for Refusing {
        async fn open(
            &mut self,
            session: &str,
            _host: &str,
            _port: u16,
            _os: &str,
            _auth: &Auth,
            _spec: &Value,
            _connect_ms: u64,
            _auth_ms: u64,
            _known: Option<&str>,
            _transport: &str,
            _via: &[ViaHop],
        ) -> Result<Reply, SidecarError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Reply {
                status: "auth".into(),
                session: Some(session.into()),
                error: Some("192.0.2.10 rejected the credentials".into()),
                ..Default::default()
            })
        }
        async fn run(
            &mut self,
            _session: &str,
            _cmd: &Allowed,
            _parser: &str,
            _also: &[String],
            _timeout_ms: u64,
        ) -> Result<Reply, SidecarError> {
            Ok(Reply::default())
        }
        async fn switch(
            &mut self,
            _session: &str,
            _kind: &str,
            _name: Option<&str>,
        ) -> Result<Reply, SidecarError> {
            Ok(Reply::default())
        }
        async fn close(&mut self, _session: &str) -> Result<Reply, SidecarError> {
            Ok(Reply::default())
        }
        async fn quit(self) {}
    }

    /// Once a login is refused, no later open reaches the engine: each is
    /// answered with the refusal, and only the one attempt is on record.
    #[tokio::test]
    async fn a_refused_login_reaches_the_engine_once() {
        let reached = Arc::new(AtomicUsize::new(0));
        let mut watched = Watched::new(Refusing(Arc::clone(&reached)));
        let auth = Auth {
            username: "reader".into(),
            password: "not-a-real-secret".into(),
            enable: None,
            private_key: None,
        };
        for word in ["ssh", "ssh_legacy", "telnet"] {
            let reply = watched
                .open(
                    "s",
                    "192.0.2.10",
                    22,
                    "generic",
                    &auth,
                    &Value::Null,
                    1000,
                    1000,
                    None,
                    word,
                    &[],
                )
                .await
                .unwrap();
            assert_eq!(reply.status, "auth", "{word}");
        }
        assert_eq!(reached.load(Ordering::SeqCst), 1);
        assert_eq!(watched.openings.len(), 1);
        assert_eq!(
            (
                watched.openings[0].over.as_str(),
                watched.openings[0].status.as_str()
            ),
            ("ssh", "auth")
        );
    }

    /// The same command in two contexts is two lines; a command only one
    /// engine's plan holds is a line with the other side empty.
    #[test]
    fn commands_are_lined_up_by_step_and_context() {
        use corelens_collect::run::{CommandOutcome, StepResult};
        let step = |id: &str, cmd: &str, context: Option<(&str, &str)>| {
            let mut s = blank_step();
            s.id = id.into();
            s.cmd = cmd.into();
            s.context = context.map(|(k, n)| (k.to_string(), n.to_string()));
            s
        };
        let result = |s: &corelens_catalog::Step, raw: &str| StepResult {
            step: s.clone(),
            outcome: CommandOutcome {
                status: "ok".into(),
                raw: raw.into(),
                ..Default::default()
            },
        };
        let root = step("arp", "get system arp", Some(("vdom", "root")));
        let guest = step("arp", "get system arp", Some(("vdom", "guest")));
        let only = step("lldp", "get lldp neighbors", None);
        let rust = DeviceRun {
            plan: Some(corelens_catalog::Plan {
                steps: vec![root.clone(), guest.clone(), only.clone()],
                skipped: vec![],
            }),
            results: vec![
                result(&root, "a\n"),
                result(&guest, "b\n"),
                result(&only, "c\n"),
            ],
            ..Default::default()
        };
        let sidecar = DeviceRun {
            plan: Some(corelens_catalog::Plan {
                steps: vec![root.clone(), guest.clone()],
                skipped: vec![],
            }),
            results: vec![result(&root, "a\n"), result(&guest, "b\n")],
            ..Default::default()
        };
        let lines = lines_of(&rust, &sidecar);
        assert_eq!(
            lines.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(),
            [
                "get system arp [vdom root]",
                "get system arp [vdom guest]",
                "get lldp neighbors"
            ]
        );
        assert!(lines[0].rust.is_some() && lines[0].sidecar.is_some());
        assert!(lines[2].rust.is_some() && lines[2].sidecar.is_none());
    }

    fn blank_step() -> corelens_catalog::Step {
        corelens_catalog::Step {
            id: String::new(),
            cmd: String::new(),
            gate: String::new(),
            because: vec![],
            parser: "none".into(),
            feeds: vec![],
            weight: corelens_catalog::Weight::Light,
            timeout: 30,
            verified: corelens_catalog::Verified::Unverified,
            context: None,
            scope: None,
        }
    }
}
