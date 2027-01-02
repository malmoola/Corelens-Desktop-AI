//! A device session in Rust, over `corelens_discover::ssh::Device`: the
//! four operations of [`CollectorSession`], driven by a catalog's
//! `session:` block.
//!
//! **The engine every collection uses.** It carries every OS's sessions,
//! the fingerprint pass's and a live question's included. Until version
//! 2.31.0 a Python engine could carry them instead; this one was built to
//! give the same replies, and where it knowingly reads a reply another
//! way, the list below says so.
//!
//! What it does, and how each reply is read (`text`):
//!
//! - **The host key first.** The key the device presents is checked against
//!   the one remembered before any credential is sent; a different key is
//!   the status `host_key`, never `error`, and nothing is typed.
//! - **A login in the shell** (`login`): where the device asks for a user
//!   name and a password after the SSH login (AireOS), each is typed when
//!   the device waits on its question, on the line still open: a notice
//!   that names a user or a password is not the question.
//!   `login.username_suffix` is added to the SSH login's user name
//!   (RouterOS's console options).
//! - **The banner answer** (`banner`): the answer typed only once the
//!   banner's question has been drawn (FortiOS's post-login banner), or a
//!   line end where the catalog gives no answer (ProCurve's "any key"),
//!   once that notice is drawn. The question is waited for while the
//!   device goes on drawing, five seconds at most, and a line of the
//!   banner shaped like a prompt does not end the wait: only the prompt on
//!   the line still open does, and a device at its prompt is typed
//!   nothing. Where the question is asked at the SSH login itself
//!   (PAN-OS), the answer is given there, to the prompt that holds the
//!   catalog's question and to no other (`login_banner`). The session
//!   that is opened to find out what a device is has no catalog: the run
//!   hands it every catalog's banner (`banners`), and it answers the one
//!   whose question it is asked, at the login or in the shell.
//! - **The prompt** is the catalog's `prompt_pattern`, or its privilege
//!   levels' patterns together, compiled once and kept by the engine
//!   (`Patterns`) for every session after. Junos's `{master:0}` line above
//!   the prompt is part of its pattern, and taken out with it
//!   (`strip_context_lines`). With `prompt_echo_twice` (RouterOS) a reply
//!   ends at the prompt drawn twice and the second echo of the command is
//!   taken out of it. `return_char` is the line end the device wants.
//!   The prompt a device draws at a line end is the last text shaped like
//!   one, on the line it leaves open, never a line of the message of the
//!   day before it, where scrapli takes the first.
//! - **Terminal codes** are taken out of every chunk read, as scrapli
//!   takes them out (`ansi`), and with them a character set chosen and a
//!   keypad mode, which scrapli leaves in; only `ESC` starts one, where
//!   scrapli's pattern also takes two bytes that are part of a character
//!   in UTF-8 text. One that the end of a packet cuts in two is
//!   held back and taken out whole with the next chunk, where scrapli,
//!   reading several packets at once, rarely meets one cut.
//! - **Privilege**: the level the prompt shows, and `escalate` (with the
//!   secret when `escalate_auth` and the device asks for it) to reach
//!   `default_privilege`. The secret is typed once: a device that asks
//!   for it again has refused it, which is the status `auth` at once, and
//!   nothing more is typed.
//! - **Paging**: `on_open` (or `paging.off`) once logged in, each reply
//!   checked for a refusal, which the open reply names (`steps_refused`);
//!   `paging.check` and `restore` put back what was found; with
//!   `paging.answer_more` each pager marker is answered with a space
//!   instead. A reply that stops at a marker with no prompt after it is
//!   answered and read page by page wherever paging was meant to be off
//!   (it was refused), and the reply says so (`paged`); the Python engine
//!   did not. A paged reply loses every marker however long it is, and a
//!   character a packet's end cuts in two is read whole.
//! - **The session's own prompt**, as the device drew it at a line end
//!   (at open, after privilege, after a context), ends a reply at once. A
//!   line only shaped like a prompt (a banner quoting another device's)
//!   ends one only if nothing more comes for a moment, and is then taken
//!   as the prompt from that reply on (`prompt_changed` on the reply). The
//!   session's own prompt with a message after it (a log line printed just
//!   after it) ends a reply the same way.
//!   Only the prompt at the end is taken out of a reply, where scrapli
//!   takes out every line the prompt's pattern matches (the conformance
//!   suite counts that as no difference). A step that changes the prompt
//!   (`escalate`, a context's steps) ends on the pattern, and its prompt
//!   is the session's after it.
//! - **The echo** is waited for ten seconds at most, whatever the
//!   command's wait. Every character of the command arriving in order, a
//!   log message among them, is taken as the echo once two seconds pass
//!   without the exact one, as scrapli's `comms_roughly_match_inputs`.
//! - **A command's wait** (the catalog's `timeout`) is how long nothing may
//!   arrive: a reply still arriving is read up to three times as long
//!   overall, ten minutes at most. To the Python engine the same field
//!   was the whole time a command may take (scrapli's `timeout_ops`).
//! - **A command that times out** says what it was waiting for and what
//!   had arrived (`stall`: the write, the echo, the prompt, the pager or
//!   the overall limit; the bytes, the silence before the deadline, and the
//!   end of the reply with its secrets masked). Where it timed out in
//!   silence and the session's own prompt is known, two line ends are
//!   sent: a prompt after each, with nothing before the second, keeps the
//!   session open for the commands after it (`session_kept`); otherwise
//!   it is closed. A connection found closed mid-command takes the session
//!   with it, as a timeout does (`session_closed`), and so does a reply
//!   given up on because it passed the size cap with no prompt: the device
//!   is still sending it, so the session is closed and the reply says that,
//!   not that the connection was lost. SSH keepalives every
//!   thirty seconds of silence keep a firewall between from dropping a
//!   quiet session; asks a device leaves unanswered do not end one during
//!   a long silent command.
//! - **Contexts**: `contexts.detect` and `list` once logged in, `enter`,
//!   `enter_global` and `leave` on a switch.
//! - **Closing**: back to the system context, paging restored, then
//!   `on_close`'s steps, with `confirm`'s answer when the device asks.
//! - **Refusals**: a reply holding one of `failed_when_contains` is
//!   `unsupported`.
//!
//! Every byte written goes through `wire`: a command only as an
//! [`Allowed`] (the read-only allowlist made it), a session step only
//! inside the step vocabulary, the secret only as `Hidden`. Nothing here
//! writes a log line; the replies carry no secret.
//!
//! How the device is reached is the caller's to say (`run.rs` decides it
//! per its policy, never this engine):
//!
//! - **`ssh`**: the newer algorithms only (`modern_device_algorithms`). A
//!   device that agrees on none of them is answered as that
//!   (`ssh_no_common_algorithm`, and what it offers in `ssh_device_offers`),
//!   and one whose key exchange started and did not complete as that
//!   (`ssh_key_exchange_refused`): either is a reason for the caller's
//!   second connection with the older ones, and neither for telnet.
//! - **`ssh_legacy`**: the older algorithms `network_device_algorithms`
//!   adds after the newer ones: for a device a person named, or for the
//!   second connection `run.rs` makes to one that agreed on nothing newer.
//!   Never chosen here. The algorithms agreed are in the open reply
//!   (`ssh_algorithms`), for the run's log.
//! - A session that did not open says whether the device's SSH server had
//!   answered (`ssh_answered`): the caller then sends its login no other way.
//! - **`telnet`**: `TelnetDevice`, in clear text, with no host key; asked
//!   for only where the person allowed telnet for the device.
//! - **Through other devices** (`via`): an SSH session to the first, whose
//!   host key is checked as any other before a credential is sent, then
//!   each device's own `ssh` to the next (`Device::hop_from`, the classic
//!   crawler's hop). Each hop command must be exactly the one its dialect
//!   spells for the next device, or nothing is contacted.
//! - **Through a jump server** (the first of `via`, `ViaHop::jump_server`):
//!   an SSH session to the jump server with its own login, its host key
//!   checked first, then a `direct-tcpip` tunnel to the next device and
//!   that device's own SSH session inside it (`Device::open_for_engine`).
//!   Nothing is typed on the jump server. The device's host key is checked
//!   here, as a direct session's is, and reported (`host_key`); the jump
//!   server's is reported as `jump_host_key`. Devices typed on may follow it.
//!
//! **Patience.** The device's SSH banner and key exchange, the session
//! channel and the shell's answer are each waited for as long as the login
//! is, never under thirty seconds, and never longer: a management plane
//! slow to send its banner is still reached, and one that answers the
//! handshake and then nothing is given up on.
//!
//! Not carried yet, and answered `unsupported` so the caller says so: a
//! login by key.

pub mod text;
pub mod wire;

#[cfg(test)]
mod scripted;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_catalog::textfsm::Engine;
use corelens_discover::hop::{HopDialect, HopPort, SshClient};
use corelens_discover::hostkeys::{host_id, HostKeyStore};
use corelens_discover::ssh::{
    BannerAnswer, Bastion, Credentials, Device, Handshake, Keepalive, NotOpened, Received, Secret,
    SshError, SshOptions,
};
use corelens_discover::telnet::TelnetDevice;
use fancy_regex::Regex;
use serde_json::{json, Value};
use tokio::time::Instant;

use crate::run::ViaHop;
use crate::session::{check, Allowed, Auth, CollectorSession, Reply, SessionError, StartSession};
use text::{Paged, PagedReply};
use wire::{Hidden, LoginName, Out, SessionStep};

/// The prompt for a session whose catalog names none: anything that ends
/// as a CLI prompt does.
const LOOSE_PROMPT: &str = r"^.*[>#$%\]]\s*$";

/// How long a session step, a privilege change and a prompt may take.
const STEP_WAIT: Duration = Duration::from_secs(15);
/// A question for a user name, as `enable` asks one on some switches
/// before the password (AOS-S with a manager user name, ICX with
/// `aaa authentication enable`): the escalation secret is never typed at it.
const USER_NAME_QUESTION: &str = r"(?i)(user ?name|login)\s*:\s*$";
const PROMPT_WAIT: Duration = Duration::from_secs(30);
/// What a device answers a command an account may not run (TACACS command
/// authorization, a role allowed only some commands), lower case.
const NOT_ALLOWED: [&str; 2] = ["authorization failed", "not authorized"];
/// How long a closing step waits for the device to ask its question.
const CONFIRM_WAIT: Duration = Duration::from_secs(2);
/// How long the session looks for a banner's question once logged in,
/// while the device is still drawing what comes before it: a notice of
/// many lines from a slow management plane takes seconds to arrive.
const BANNER_WAIT: Duration = Duration::from_secs(5);
/// How long a device that sends nothing at all once logged in is waited
/// on for a banner's question where its prompt was read by the login
/// already (a telnet login, a hop through another device): it is asking
/// nothing. A shell opened over SSH from here is given all of
/// [`BANNER_WAIT`] to draw its first line.
const BANNER_QUIET: Duration = Duration::from_secs(1);
/// The least the SSH banner, the channel and the shell are waited for,
/// however short the login's own wait.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// How long a write may wait for the connection to take it. A command is a
/// few bytes; a connection that takes none in this time has stopped, and
/// waiting on is waiting for the operating system to give it up, which can
/// take a quarter of an hour.
const WRITE_WAIT: Duration = Duration::from_secs(15);

/// How long a session is given to close, once for the device's own
/// leaving (context, paging, log-out) and once for the connection. A device
/// that answers neither is dropped, and the run goes on.
const CLOSE_WAIT: Duration = Duration::from_secs(10);

/// The longest the echo of what was typed is waited for, however long the
/// command may take: a device that has not echoed a command in this time
/// has not taken it.
const ECHO_WAIT: Duration = Duration::from_secs(10);

/// How long an echo that matches only loosely (every character of the
/// command in order, a log message among them) waits for the exact echo
/// before it is taken as the echo.
const LOOSE_ECHO_AFTER: Duration = Duration::from_secs(2);

/// How long a reply that ends on a line shaped like a prompt, but not the
/// session's own, waits for more before that line is taken as the
/// session's prompt from then on.
const PROMPT_SETTLE: Duration = Duration::from_millis(1500);

/// A command's wait is how long nothing may arrive; a reply still
/// arriving is waited for up to this many times as long overall, and
/// never longer than [`OVERALL_MOST`].
const OVERALL_TIMES: u32 = 3;
const OVERALL_MOST: Duration = Duration::from_secs(600);

/// How long a session whose command timed out in silence is given to show
/// it still answers: a line end brings its prompt back, and a second one
/// brings it back with nothing before it.
const CARRY_ON_WAIT: Duration = Duration::from_secs(10);

/// How long a reply is waited for: `idle` with nothing arriving, and never
/// past `ceiling` however much keeps arriving.
#[derive(Debug, Clone, Copy)]
struct Patience {
    idle: Duration,
    until: Instant,
    ceiling: Instant,
}

impl Patience {
    /// For a command whose wait is `idle`, sent at `started`.
    fn new(idle: Duration, started: Instant) -> Patience {
        let overall = (idle * OVERALL_TIMES).min(OVERALL_MOST).max(idle);
        Patience {
            idle,
            until: Instant::now() + idle,
            ceiling: started + overall,
        }
    }

    /// Something arrived: the wait starts again, up to the ceiling.
    fn heard(&mut self) {
        self.until = Instant::now() + self.idle;
    }

    fn deadline(&self) -> Instant {
        self.until.min(self.ceiling)
    }

    /// Whether the wait now ends at the ceiling rather than in silence.
    fn at_ceiling(&self) -> bool {
        self.ceiling <= self.until
    }
}

/// How a reply read so far ends.
enum Ending {
    /// On the session's own prompt.
    Own(String),
    /// On the prompt's pattern, where the session's own prompt is not
    /// known (or may have changed, after a step that changes it).
    Pattern,
    /// On a line shaped like a prompt that is not the session's own.
    Shape(String),
    /// Past the session's own prompt: drawn on a line of its own, with a
    /// message after it that the device printed in the same breath (a log
    /// line). The reply is whole if nothing more comes.
    Passed,
    /// Not yet.
    Not,
}

/// Close `link`, or give it up after [`CLOSE_WAIT`].
async fn close_link<L: Link>(link: L) {
    let _ = tokio::time::timeout(CLOSE_WAIT, link.close()).await;
}
/// The most a reply may grow to before it is given up on.
const MAX_REPLY_BYTES: usize = corelens_discover::ssh::DEFAULT_MAX_OUTPUT_BYTES;

/// Patterns compiled once and kept: the prompt, each privilege level's,
/// each escalation question's, each context probe's. Shared by every
/// session an engine opens.
#[derive(Default)]
pub struct Patterns {
    compiled: Mutex<HashMap<String, Arc<Regex>>>,
    count: AtomicUsize,
}

impl Patterns {
    /// `pattern` compiled with `flags` (`mi`, `m`), from the cache when it
    /// has been compiled before.
    pub fn get(&self, flags: &str, pattern: &str) -> Result<Arc<Regex>, String> {
        let key = format!("(?{flags}){pattern}");
        if let Some(r) = self.compiled.lock().map_err(|e| e.to_string())?.get(&key) {
            return Ok(Arc::clone(r));
        }
        let r = Arc::new(
            Regex::new(&key)
                .map_err(|e| format!("the pattern {pattern:?} does not compile: {e}"))?,
        );
        self.count.fetch_add(1, Ordering::Relaxed);
        self.compiled
            .lock()
            .map_err(|e| e.to_string())?
            .insert(key, Arc::clone(&r));
        Ok(r)
    }

    /// How many patterns have been compiled, for a test.
    pub fn compiled(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }
}

/// What was waited for when time ran out, and what had arrived: the
/// evidence that tells a device that never echoed from one that went
/// silent after the echo, one still sending when time ran out, and one
/// stopped at a pager's marker.
#[derive(Debug)]
struct Stalled {
    /// What was waited for, in words.
    what: String,
    /// `write` (the connection took nothing), `echo` (the command was not
    /// echoed), `prompt` (nothing more and no prompt after the line end for
    /// the command's wait), `pager` (the reply stopped at a pager's marker
    /// and went no further) or `overall` (the reply was still arriving when
    /// the command's overall limit ran out).
    phase: &'static str,
    /// What arrived during the wait that failed: since the command was
    /// written for `echo`, since the line end for `prompt` and `pager`.
    seen: Vec<u8>,
    /// How many bytes that was, all told (`seen` keeps only its end).
    bytes: usize,
    /// How long nothing at all had arrived when time ran out.
    quiet: Duration,
}

impl Stalled {
    fn new(what: String) -> Stalled {
        Stalled {
            what,
            phase: "prompt",
            seen: Vec::new(),
            bytes: 0,
            quiet: Duration::ZERO,
        }
    }
}

/// How much of the end of what arrived a stall keeps.
const STALL_KEEP: usize = 4096;
/// How many characters of it the reply carries.
const STALL_TAIL_CHARS: usize = 300;

/// `chunk` added to `seen`, of which only the last [`STALL_KEEP`] bytes are kept.
fn keep_end(seen: &mut Vec<u8>, chunk: &[u8]) {
    seen.extend_from_slice(chunk);
    if seen.len() > STALL_KEEP {
        seen.drain(..seen.len() - STALL_KEEP);
    }
}

/// Why an operation on a session stopped.
#[derive(Debug)]
enum Trouble {
    /// No prompt in the time given.
    Timeout(Stalled),
    /// The device closed the session, or the channel failed.
    Closed(String),
    /// A step outside the vocabulary, or a command the allowlist refuses.
    Refused(String),
    /// The login was not accepted, by the device or by the shell that
    /// asks for it again.
    Auth(String),
    /// The login was taken, and the secret a privilege level asks for was
    /// not.
    Secret(String),
    /// Something the device or the catalog does not have (a context).
    Unsupported(String),
    /// Anything else, said plainly.
    Failed(String),
}

impl Trouble {
    fn status(&self) -> &'static str {
        match self {
            Trouble::Timeout(_) => "timeout",
            Trouble::Closed(_) | Trouble::Failed(_) => "error",
            Trouble::Refused(_) => "refused",
            Trouble::Auth(_) | Trouble::Secret(_) => "auth",
            Trouble::Unsupported(_) => "unsupported",
        }
    }

    fn message(&self) -> String {
        match self {
            Trouble::Timeout(s) => s.what.clone(),
            Trouble::Closed(m)
            | Trouble::Refused(m)
            | Trouble::Auth(m)
            | Trouble::Secret(m)
            | Trouble::Unsupported(m)
            | Trouble::Failed(m) => m.clone(),
        }
    }

    /// A timeout with what the wait that failed saw: `seen` is the end of
    /// it and `bytes` its whole size. A reply left at a pager's marker is
    /// a stall at the pager, not at the prompt. A stalled write stays one,
    /// and so does a reply cut at the overall limit.
    fn during(self, phase: &'static str, seen: &[u8], bytes: usize) -> Trouble {
        match self {
            Trouble::Timeout(mut s) if s.phase != "write" => {
                if s.phase != "overall" {
                    s.phase = if phase == "prompt" && text::at_marker(seen) {
                        "pager"
                    } else {
                        phase
                    };
                }
                s.seen = seen[seen.len().saturating_sub(STALL_KEEP)..].to_vec();
                s.bytes = bytes;
                Trouble::Timeout(s)
            }
            t => t,
        }
    }
}

/// One privilege level of the catalog.
#[derive(Debug, Clone)]
struct Level {
    name: String,
    pattern: String,
    escalate: Option<String>,
    escalate_auth: bool,
    escalate_prompt: Option<String>,
    previous: Option<String>,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn text_of(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn levels_of(spec: &Value) -> Vec<Level> {
    let Some(map) = spec.get("privilege_levels").and_then(Value::as_object) else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(name, l)| {
            Some(Level {
                name: name.clone(),
                pattern: l.get("pattern")?.as_str()?.to_string(),
                escalate: l.get("escalate").and_then(text_of),
                escalate_auth: l
                    .get("escalate_auth")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                escalate_prompt: l.get("escalate_prompt").and_then(text_of),
                previous: l.get("previous").and_then(text_of),
            })
        })
        .collect()
}

/// The session's prompt: the catalog's own pattern, or every privilege
/// level's together, or the loose one.
pub fn prompt_pattern(spec: &Value) -> String {
    if let Some(p) = spec.get("prompt_pattern").and_then(text_of) {
        return p;
    }
    let levels = levels_of(spec);
    if levels.is_empty() {
        return LOOSE_PROMPT.to_string();
    }
    levels
        .iter()
        .map(|l| format!("(?:{})", l.pattern))
        .collect::<Vec<_>>()
        .join("|")
}

/// `return_char`: a carriage return and a line feed, or a carriage
/// return, where the catalog says the device wants one; a line feed
/// otherwise.
fn line_end(spec: &Value) -> &'static str {
    match spec.get("return_char").and_then(Value::as_str) {
        Some("\r\n") => "\r\n",
        Some("\r") => "\r",
        _ => "\n",
    }
}

/// A suffix the SSH login's user name may carry: `+` and letters and
/// digits, as RouterOS's console options are written, and nothing else.
fn is_login_option(suffix: &str) -> bool {
    suffix
        .strip_prefix('+')
        .is_some_and(|o| !o.is_empty() && o.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// `{vdom}`, `{vsys}`, `{ctx}` and the rest filled with `name`.
fn fill(step: &str, name: &str, kind: &str) -> String {
    let mut out = step.replace(&format!("{{{kind}}}"), name);
    for p in ["{vrf}", "{vdom}", "{vsys}", "{ctx}", "{context}"] {
        out = out.replace(p, name);
    }
    out
}

/// The question a device asks at its SSH login, before any shell, and the
/// answer to it, from the catalog's `banner`: a firewall that has its
/// login notice accepted there. The answer is given only to a prompt of
/// the login that holds the question's text, and that prompt is never
/// given the password. One line each and nothing else; a banner with no
/// answer (a key pressed in the shell) is not one of these.
fn login_banner(spec: &Value) -> Option<BannerAnswer> {
    login_notice(spec.get("banner")?)
}

/// One `banner` as a question of the SSH login and its answer, where it
/// is one ([`login_banner`]).
fn login_notice(banner: &Value) -> Option<BannerAnswer> {
    let banner = Some(banner).filter(|b| b.is_object())?;
    let prompt = banner.get("prompt").and_then(text_of)?;
    let answer = banner.get("answer").and_then(text_of)?;
    let one_line = |s: &str| !s.trim().is_empty() && !s.chars().any(char::is_control);
    (one_line(&prompt) && one_line(&answer)).then_some(BannerAnswer { prompt, answer })
}

/// Every question a device may ask at its SSH login that this session has
/// an answer to: the catalog's own ([`login_banner`]), and, for the
/// session that is opened to find out what a device is and has no
/// catalog yet, the one of each catalog, which the run hands it as
/// `banners`. Without them a firewall that has its notice accepted at the
/// login refused that session, and was never identified. Each answer is
/// given only to a prompt that holds its own question's text.
fn login_banners(spec: &Value) -> Vec<BannerAnswer> {
    let mut all: Vec<BannerAnswer> = login_banner(spec).into_iter().collect();
    for known in known_banners(spec) {
        if let Some(notice) = login_notice(known) {
            if !all.contains(&notice) {
                all.push(notice);
            }
        }
    }
    all
}

/// The `banners` a run hands the session that is opened to find out what
/// a device is: each catalog's `banner`, as the catalog has it.
fn known_banners(spec: &Value) -> &[Value] {
    spec.get("banners")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The `logins` a run hands the session that is opened to find out what
/// a device is: each catalog's `login`, the question a device asks for
/// the user name in its shell and the one it asks for the password. One
/// line each, and both or neither.
fn known_logins(spec: &Value) -> Vec<(String, String)> {
    let one_line = |s: &str| !s.trim().is_empty() && !s.chars().any(char::is_control);
    spec.get("logins")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|login| {
            let user = login.get("username_prompt").and_then(text_of)?;
            let password = login.get("password_prompt").and_then(text_of)?;
            (one_line(&user) && one_line(&password)).then_some((user, password))
        })
        .collect()
}

/// What a device not yet known asks before it draws its prompt.
enum Asked {
    /// A banner's question, by its place among those waited for.
    Banner(usize),
    /// A shell login's question for the user name, by its place likewise.
    Login(usize),
}

/// The byte stream a session talks over: an SSH shell on the device, or
/// a scripted console in a test.
pub trait Link: Send {
    /// Write `bytes` as they are.
    fn send_bytes(&mut self, bytes: &[u8]) -> impl Future<Output = Result<(), String>> + Send;
    /// The next bytes that arrive, waiting at most `wait`.
    fn next_bytes(&mut self, wait: Duration) -> impl Future<Output = Received> + Send;
    /// End the connection.
    fn close(self) -> impl Future<Output = ()> + Send
    where
        Self: Sized;
}

impl Link for Device {
    async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        Device::send_bytes(self, bytes)
            .await
            .map_err(|e| e.to_string())
    }

    async fn next_bytes(&mut self, wait: Duration) -> Received {
        Device::next_bytes(self, wait).await
    }

    async fn close(self) {
        Device::close(self).await
    }
}

/// What a session runs over: an SSH shell, or telnet.
pub enum Carrier {
    Ssh(Box<Device>),
    Telnet(Box<TelnetDevice>),
}

impl Link for Carrier {
    async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        match self {
            Carrier::Ssh(d) => Device::send_bytes(d, bytes)
                .await
                .map_err(|e| e.to_string()),
            Carrier::Telnet(t) => t.send_bytes(bytes).await.map_err(|e| e.to_string()),
        }
    }

    async fn next_bytes(&mut self, wait: Duration) -> Received {
        match self {
            Carrier::Ssh(d) => Device::next_bytes(d, wait).await,
            Carrier::Telnet(t) => t.next_bytes(wait).await,
        }
    }

    async fn close(self) {
        match self {
            Carrier::Ssh(d) => Device::close(*d).await,
            Carrier::Telnet(t) => (*t).close().await,
        }
    }
}

/// Set in an open reply of status `host_key` where the device asked for,
/// reached from another's prompt, showed a key that is not the one kept.
pub(crate) const FAR_KEY_REFUSED: &str = "far_key_refused";

/// The field of an open's answer with each hop that found nothing on the
/// port it named and went to 22 instead: the device it was typed on, the
/// one it reached and that port.
pub(crate) const HOPS_ON_22: &str = "hops_on_22";

/// Whether `command` is exactly a spelling of `ssh` to `next` as `user`,
/// naming `port`, the one the run logs in on, or none: a hop command is
/// one of the forms Corelens builds, with a user and an address it may
/// type, or nothing is sent.
fn is_a_hop(command: &str, user: &str, next: &str, port: u16) -> bool {
    corelens_discover::hop::check_words(user, next).is_ok()
        && HopDialect::ALL.into_iter().any(|d| {
            d.ssh_command(user, next) == command
                || SshClient::ALL
                    .into_iter()
                    .any(|c| d.ssh_command_to(user, next, port, c).as_deref() == Some(command))
        })
}

/// The line still open at the end of `arrived`, where it ends as a CLI
/// prompt does and names something. Only that line: a banner's lines
/// before it end in the same marks (`##########`) and are not the prompt.
fn open_prompt_line(loose: &Regex, arrived: &[u8]) -> Option<String> {
    let open = arrived.rsplit(|b| *b == b'\n').next().unwrap_or_default();
    let line = String::from_utf8_lossy(open);
    let line = line.trim();
    let names = line.chars().any(char::is_alphanumeric);
    (names && text::found(loose, line)).then(|| line.to_string())
}

/// The prompt line a device draws when a line is ended, before anything
/// is known of it: the line it leaves open, ended as a CLI prompt is.
async fn first_prompt<L: Link>(
    device: &mut L,
    patterns: &Patterns,
    wait: Duration,
) -> Result<String, Trouble> {
    let loose = patterns.get("mi", LOOSE_PROMPT).map_err(Trouble::Failed)?;
    let deadline = Instant::now() + wait;
    // Over telnet a write has no limit of its own: a device that has
    // stopped reading would hold this one for as long as it liked.
    let write_wait = WRITE_WAIT.min(wait);
    match tokio::time::timeout(write_wait, device.send_bytes(b"\n")).await {
        Ok(sent) => sent.map_err(|e| Trouble::Closed(format!("connection lost: {e}")))?,
        Err(_) => {
            return Err(Trouble::Timeout(Stalled {
                phase: "write",
                ..Stalled::new(format!(
                    "the first device to go through took nothing written for {} s",
                    write_wait.as_secs()
                ))
            }))
        }
    }
    let mut buf = Vec::new();
    let mut cleaner = text::Cleaner::default();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match device.next_bytes(left).await {
            Received::Data(d) => buf.extend(cleaner.feed(&d)),
            Received::Quiet => {
                return Err(Trouble::Timeout(Stalled::new(
                    "no prompt from the first device to go through".into(),
                )))
            }
            Received::Closed => {
                return Err(Trouble::Closed(
                    "the first device to go through closed the session".into(),
                ))
            }
        }
        if let Some(prompt) = open_prompt_line(&loose, &buf) {
            return Ok(prompt);
        }
        if buf.len() > MAX_REPLY_BYTES {
            return Err(Trouble::Failed(
                "no prompt from the first device to go through".into(),
            ));
        }
    }
}

/// What kept a connection from becoming a session, where the failure
/// itself says: a port nobody answered on, or one that refused. Every
/// other failure is said by its status.
fn not_opened(e: &SshError) -> Option<&'static str> {
    match e {
        SshError::ConnectTimeout { .. } => Some(crate::failure::NO_ANSWER),
        SshError::Connect { source, .. }
            if source.kind() == std::io::ErrorKind::ConnectionRefused =>
        {
            Some(crate::failure::CONNECTION_REFUSED)
        }
        SshError::Connect { host, source, .. } if crate::failure::name_not_found(host, source) => {
            Some(crate::failure::NAME_UNKNOWN)
        }
        // No route to it, or the system's own wait ran out: nothing answered.
        SshError::Connect { .. } => Some(crate::failure::NO_ANSWER),
        SshError::WindowsHost { .. } => Some(crate::failure::WINDOWS_HOST),
        SshError::ServerHost { .. } => Some(crate::failure::SERVER_HOST),
        _ => None,
    }
}

/// An SSH failure as the open reply's status and words.
fn ssh_failure(e: SshError) -> (&'static str, String) {
    match e {
        SshError::HostKeyChanged(why) => ("host_key", format!("{why} Nothing was sent.")),
        e @ (SshError::AuthFailed { .. } | SshError::NoPasswordLogin { .. }) => {
            ("auth", e.to_string())
        }
        e @ (SshError::ConnectTimeout { .. }
        | SshError::AuthTimeout { .. }
        | SshError::Unanswered { .. }) => ("timeout", e.to_string()),
        e => ("error", e.to_string()),
    }
}

/// The setting that offers the older SSH algorithms to a device at once,
/// on its first connection, as the discovery form names it. A device not
/// named there that agrees on none of the newer ones is still connected to
/// once more with the older ones, unless the run forbids that.
pub const OLDER_SSH_SETTING: &str = "Offer the older SSH algorithms at once to these devices";

/// The open reply for an SSH session to `host` that could not be opened.
/// A device that agreed on no algorithm offered is said as that, and
/// marked `ssh_no_common_algorithm`, with what it offers where nothing was
/// agreed (`ssh_device_offers`, names only); where only the newer
/// algorithms were offered the reply says so and names the setting that
/// offers the device the older ones at once. A device whose key exchange
/// started and did not complete (a group too small is the usual reason)
/// is marked `ssh_key_exchange_refused`, and where only the newer
/// algorithms were offered the reply names the same setting: with the
/// older ones it is connected to once more with the group exchanges left
/// out. A device
/// whose SSH server answered, whatever stopped the session after that, is
/// marked `ssh_answered`: it speaks SSH, so nothing here is a reason to
/// send its login over telnet.
fn ssh_refused(session: &str, host: &str, legacy: bool, refused: NotOpened) -> Reply {
    let NotOpened {
        error: e,
        ssh_answered,
    } = refused;
    let mut extra = HashMap::new();
    if ssh_answered {
        extra.insert("ssh_answered".into(), json!(true));
    }
    if let Some((what, names)) = e.device_offers() {
        extra.insert(
            "ssh_device_offers".into(),
            json!(format!("for the {what} it offers {}", names.join(", "))),
        );
    }
    if let Some(word) = not_opened(&e) {
        extra.insert(crate::failure::NOT_OPENED.into(), json!(word));
    }
    let (status, why) = if e.no_common_algorithm() {
        extra.insert("ssh_no_common_algorithm".into(), json!(true));
        let why = if legacy {
            format!("{host} answered SSH but agreed on none of the algorithms offered, the older ones included: {e}")
        } else {
            format!("{host} answered SSH but agreed on none of the newer algorithms, the only ones this connection offered; with its address under \"{OLDER_SSH_SETTING}\" the older ones are offered as well: {e}")
        };
        ("error", why)
    } else if e.key_exchange_refused() {
        extra.insert("ssh_key_exchange_refused".into(), json!(true));
        let why = if legacy {
            e.to_string()
        } else {
            format!("{e}; only the newer algorithms were offered, and with its address under \"{OLDER_SSH_SETTING}\" it is connected to once more with the group exchanges left out")
        };
        ("error", why)
    } else {
        ssh_failure(e)
    };
    Reply {
        id: Value::Null,
        status: status.into(),
        session: Some(session.into()),
        error: Some(why),
        extra,
        ..Default::default()
    }
}

/// One open session on one device.
struct Live<L: Link = Carrier> {
    host: String,
    os: String,
    device: L,
    spec: Value,
    patterns: Arc<Patterns>,
    prompt: Arc<Regex>,
    /// The prompt's pattern as the catalog gives it.
    prompt_text: String,
    answers_more: bool,
    /// The secret a privilege level asks for.
    secret: Hidden,
    /// Whether that secret is an enable password the run was given, or the
    /// login's own password standing in for one it was not.
    enable_given: bool,
    /// The login, for a device that asks for it again in its shell.
    user: String,
    password: Hidden,
    /// What ends a line: `return_char`, or a line feed.
    line_end: &'static str,
    /// RouterOS draws the prompt and the command twice (`prompt_echo_twice`).
    echo_twice: bool,
    /// ExtremeXOS counts the commands typed in the session in its prompt
    /// (`prompt_counts_commands`): `name.3 #`, then `name.4 #`.
    counts_commands: bool,
    contexts: Vec<String>,
    context_kind: Option<String>,
    has_contexts: bool,
    original_paging: Option<String>,
    current_context: Option<String>,
    /// Set once a command timed out: the session is closed then, and
    /// every later operation says so.
    dead: Option<String>,
    /// Reads the stream, holding back a terminal code a chunk ends inside.
    cleaner: text::Cleaner,
    /// When the device last sent anything.
    last_heard: Instant,
    /// Set when a reply stopped at a pager's marker on a session whose
    /// catalog turns paging off: paging was not turned off after all.
    paged_unasked: bool,
    /// The opening steps the device answered with a refusal, and its words.
    refused_steps: Vec<(String, String)>,
    /// The prompt the device drew, as [`text::prompt_line`] gives it: found
    /// at a line end (at open, after privilege, after a context), or the
    /// one a reply ended on. A reply ends at once on it; a line that only
    /// has the prompt's shape ends one only if nothing more comes.
    seen_prompt: Option<String>,
    /// Set while a step that changes the prompt (a privilege, a context) is
    /// read: its reply ends on the prompt's pattern, and the prompt it ends
    /// on is the session's from then on.
    expect_change: bool,
    /// The prompt changing under a command, from and to, for its reply.
    prompt_changes: Vec<(String, String)>,
    /// The login read the device's prompt before this session had the
    /// line (a telnet login, a hop through another device): nothing more
    /// comes until something is typed. A shell opened over SSH from here
    /// has drawn nothing yet, and what it draws first may take a while.
    prompt_read_at_login: bool,
}

impl<L: Link> Live<L> {
    async fn write(&mut self, out: Out<'_>) -> Result<(), Trouble> {
        let bytes = match out {
            Out::Return => self.line_end.as_bytes().to_vec(),
            other => other.bytes(),
        };
        match tokio::time::timeout(WRITE_WAIT, self.device.send_bytes(&bytes)).await {
            Ok(sent) => sent.map_err(|e| Trouble::Closed(format!("connection lost: {e}"))),
            Err(_) => Err(Trouble::Timeout(Stalled {
                phase: "write",
                quiet: self.last_heard.elapsed(),
                ..Stalled::new(format!(
                    "{} took nothing written for {} s",
                    self.host,
                    WRITE_WAIT.as_secs()
                ))
            })),
        }
    }

    /// The next chunk, as scrapli reads one, before `deadline`.
    async fn chunk(&mut self, deadline: Instant, what: &str) -> Result<Vec<u8>, Trouble> {
        let left = deadline.saturating_duration_since(Instant::now());
        let late = |quiet: Duration| {
            Trouble::Timeout(Stalled {
                quiet,
                ..Stalled::new(format!("no prompt after {what}"))
            })
        };
        if left.is_zero() {
            return Err(late(self.last_heard.elapsed()));
        }
        match self.device.next_bytes(left).await {
            Received::Data(d) => {
                self.last_heard = Instant::now();
                Ok(self.cleaner.feed(&d))
            }
            Received::Quiet => Err(late(self.last_heard.elapsed())),
            Received::Closed => Err(Trouble::Closed(format!(
                "{} closed the session during {what}",
                self.host
            ))),
        }
    }

    /// The next chunk of a reply waited for with `patience`, which starts
    /// again once it arrives. A reply cut at the ceiling is a stall of its
    /// own (`overall`): it was still arriving.
    async fn chunk_within(
        &mut self,
        patience: &mut Patience,
        what: &str,
    ) -> Result<Vec<u8>, Trouble> {
        match self.chunk(patience.deadline(), what).await {
            Ok(chunk) => {
                patience.heard();
                Ok(chunk)
            }
            Err(Trouble::Timeout(mut s)) if patience.at_ceiling() => {
                s.phase = "overall";
                s.what = format!("{what} was still answering when its overall limit ran out");
                Err(Trouble::Timeout(s))
            }
            Err(t) => Err(t),
        }
    }

    /// The next chunk if one arrives within [`PROMPT_SETTLE`] (and within
    /// `patience`); `None` once that time has passed with nothing.
    async fn settle(
        &mut self,
        patience: &mut Patience,
        what: &str,
    ) -> Result<Option<Vec<u8>>, Trouble> {
        let until = (Instant::now() + PROMPT_SETTLE).min(patience.deadline());
        match self.chunk(until, what).await {
            Ok(chunk) => {
                patience.heard();
                Ok(Some(chunk))
            }
            Err(Trouble::Timeout(_)) => Ok(None),
            Err(t) => Err(t),
        }
    }

    /// The echo of `input`, waited for at most [`ECHO_WAIT`] (or `wait`,
    /// where that is shorter). The exact echo is taken at once; one whose
    /// characters all came in order with something between them (a log
    /// message the device printed in the middle of it) is taken once
    /// [`LOOSE_ECHO_AFTER`] has passed without the exact one. Only what
    /// came before the line end is sent is read.
    async fn read_until_input(&mut self, input: &str, wait: Duration) -> Result<(), Trouble> {
        let started = Instant::now();
        let limit = started + wait.min(ECHO_WAIT);
        let loose_at = started + LOOSE_ECHO_AFTER;
        let mut seen = Vec::new();
        loop {
            if text::echo_seen(&seen, input) {
                return Ok(());
            }
            let loose = text::echo_roughly_seen(&seen, input);
            if loose && Instant::now() >= loose_at {
                return Ok(());
            }
            let until = if loose { loose_at.min(limit) } else { limit };
            match self.chunk(until, &format!("{input:?}")).await {
                Ok(chunk) => seen.extend(chunk),
                Err(Trouble::Timeout(_)) if loose => return Ok(()),
                Err(t) => return Err(t.during("echo", &seen, seen.len())),
            }
            if seen.len() > MAX_REPLY_BYTES {
                return Err(Trouble::Failed(format!("the echo of {input:?} never came")));
            }
        }
    }

    /// The session's own prompt, where a reply may end on it at once.
    fn exact_prompt(&self) -> Option<&str> {
        if self.echo_twice || self.expect_change {
            None
        } else {
            self.seen_prompt.as_deref()
        }
    }

    /// The session's own prompt as the next command will leave it: with one
    /// more command counted, where the device counts them.
    fn next_prompt(&self) -> Option<String> {
        let own = self.exact_prompt()?;
        if self.counts_commands {
            if let Some(next) = text::with_one_more_counted(own) {
                return Some(next);
            }
        }
        Some(own.to_string())
    }

    /// A reply to the next command, to be read page by page to the
    /// session's own prompt.
    fn paged_reply<'p>(&self, prompt: &'p Regex) -> PagedReply<'p> {
        PagedReply::new(prompt)
            .ending_on(self.next_prompt().as_deref())
            .counting_from(self.exact_prompt().filter(|_| self.counts_commands))
    }

    /// `prompt` taken as the session's from now on; a change of it noted
    /// for the reply where it was not expected (`said`).
    /// An empty prompt is never taken: every reply would end on it.
    fn adopt(&mut self, prompt: String, said: bool) {
        if prompt.trim().is_empty() {
            return;
        }
        if said {
            if let Some(old) = self.seen_prompt.as_ref().filter(|old| **old != prompt) {
                self.prompt_changes.push((old.clone(), prompt.clone()));
            }
        }
        self.seen_prompt = Some(prompt);
    }

    /// How what arrived so far ends: on the session's own prompt, on a
    /// line only shaped like one, or not yet.
    fn ending(&self, buf: &[u8], prompt: &Regex) -> Ending {
        let Some(own) = self.exact_prompt() else {
            return if text::found(prompt, &text::search_window(buf)) {
                Ending::Pattern
            } else {
                Ending::Not
            };
        };
        if text::ends_on(buf, own) {
            return Ending::Own(own.to_string());
        }
        match text::ending_prompt(buf, prompt) {
            // The same prompt with the commands since counted in it.
            Some(line) if self.counts_commands && text::counts_on(own, &line) => Ending::Own(line),
            Some(line) => Ending::Shape(line),
            None if text::holds_prompt(buf, own) => Ending::Passed,
            None => Ending::Not,
        }
    }

    /// Write `out`, wait for its echo, end the line and read to the
    /// prompt: scrapli's `send_input`. The reply, processed. Where the
    /// device echoes twice (RouterOS), the reply ends at the prompt drawn
    /// twice, and the second echo is taken off its first line, as
    /// scrapli_community's RouterOS driver reads one.
    ///
    /// A reply that stops at a pager's marker with no prompt after it is
    /// paging that was not turned off (a refused `terminal length 0`): the
    /// marker is answered and the rest read page by page, as where the
    /// catalog says replies page, rather than waited on until the deadline.
    ///
    /// Where the session knows its own prompt, the reply ends at once on
    /// it; a line only shaped like a prompt (a banner quoting another
    /// device's) ends it only once [`PROMPT_SETTLE`] has passed with
    /// nothing more, and is then the session's prompt from that reply on.
    /// Only the prompt at the end is taken out of the reply then.
    ///
    /// `wait` is how long nothing may arrive; a reply still arriving is
    /// read up to [`OVERALL_TIMES`] as long overall.
    async fn send_input(
        &mut self,
        out: Out<'_>,
        echo: &str,
        wait: Duration,
    ) -> Result<String, Trouble> {
        let started = Instant::now();
        self.write(out).await?;
        self.read_until_input(echo, wait).await?;
        self.write(Out::Return).await?;
        let mut patience = Patience::new(wait, started);
        let prompt = if self.echo_twice {
            self.patterns
                .get("mi", &format!("{0}.*{0}", self.prompt_text))
                .map_err(Trouble::Failed)?
        } else {
            Arc::clone(&self.prompt)
        };
        let what = format!("{echo:?}");
        let mut buf = Vec::new();
        // A `Shape` or a `Passed` ending, waiting to see whether more comes.
        let mut settling: Option<Ending> = None;
        let reply = loop {
            let next = match settling {
                Some(_) => self.settle(&mut patience, &what).await,
                None => self.chunk_within(&mut patience, &what).await.map(Some),
            }
            .map_err(|t| t.during("prompt", &buf, buf.len()))?;
            let Some(chunk) = next else {
                match settling.take() {
                    // Nothing more came after a line shaped like a prompt:
                    // it is the prompt now.
                    Some(Ending::Shape(line)) => {
                        let reply = text::processed_before(&buf, &line);
                        self.adopt(line, true);
                        break reply;
                    }
                    // Nothing more came after the message that followed
                    // the session's own prompt.
                    _ => break text::processed(&buf, Some(&prompt)),
                }
            };
            buf.extend(chunk);
            settling = None;
            match self.ending(&buf, &prompt) {
                Ending::Own(own) => {
                    let reply = text::processed_before(&buf, &own);
                    self.adopt(own, false);
                    break reply;
                }
                Ending::Pattern => {
                    if let Some(line) =
                        text::ending_prompt(&buf, &prompt).filter(|_| !self.echo_twice)
                    {
                        self.adopt(line, false);
                    }
                    break text::processed(&buf, Some(&prompt));
                }
                waiting @ (Ending::Shape(_) | Ending::Passed) => settling = Some(waiting),
                Ending::Not => {}
            }
            if text::at_marker(&buf) {
                self.paged_unasked = true;
                let mut paged = self.paged_reply(&prompt);
                let first = paged.feed(&buf);
                break self
                    .read_paged(paged, first, &buf, &mut patience, &what)
                    .await?;
            }
            if buf.len() > MAX_REPLY_BYTES {
                return Err(Trouble::Failed(format!(
                    "more than {} MB arrived after {what} with no prompt",
                    MAX_REPLY_BYTES / (1024 * 1024)
                )));
            }
        };
        let reply = if self.echo_twice {
            text::without_second_echo(&reply, echo)
        } else {
            reply
        };
        Ok(text::without_scrolled_echo(&reply, echo))
    }

    /// The rest of a reply read page by page: each marker answered with
    /// the pager's key as it arrives, to the prompt. `next` is what the
    /// chunks already fed ask for, `arrived` what they were. A reply that
    /// ends on a line only shaped like the session's prompt is whole once
    /// nothing more has come for [`PROMPT_SETTLE`], as in `send_input`.
    async fn read_paged(
        &mut self,
        mut reply: PagedReply<'_>,
        mut next: Paged,
        arrived: &[u8],
        patience: &mut Patience,
        what: &str,
    ) -> Result<String, Trouble> {
        let mut bytes = arrived.len();
        let mut seen = Vec::new();
        keep_end(&mut seen, arrived);
        loop {
            let chunk = match next {
                Paged::PressKey => {
                    self.write(Out::PagerKey).await?;
                    self.chunk_within(patience, what).await
                }
                Paged::Whole => {
                    // The same prompt, with this command counted in it.
                    if self.counts_commands && self.exact_prompt().is_some() {
                        self.adopt(reply.ended_on(), false);
                    }
                    return Ok(reply.finish());
                }
                Paged::Settle(line) => match self
                    .settle(patience, what)
                    .await
                    .map_err(|t| t.during("prompt", &seen, bytes))?
                {
                    Some(chunk) => Ok(chunk),
                    None => {
                        self.adopt(line, true);
                        return Ok(reply.finish());
                    }
                },
                Paged::More if reply.arrived() > MAX_REPLY_BYTES => {
                    return Err(Trouble::Failed(format!(
                        "{what} sent more than {} MB",
                        MAX_REPLY_BYTES / (1024 * 1024)
                    )))
                }
                Paged::More => self.chunk_within(patience, what).await,
            }
            .map_err(|t| t.during("prompt", &seen, bytes))?;
            bytes += chunk.len();
            keep_end(&mut seen, &chunk);
            next = if chunk.is_empty() {
                Paged::More
            } else {
                reply.feed(&chunk)
            };
        }
    }

    /// What arrives until the device asks one of `questions` (its index)
    /// or waits at its prompt (`None`), before `deadline`; with `quiet`,
    /// the first of it within that time, or it is a timeout as well.
    ///
    /// The prompt counts only on the line still open, with nothing after
    /// it: a device that has drawn its prompt waits on that line, and a
    /// line of a notice shaped like a prompt has ended. Read anywhere in
    /// what arrived, such a line left a banner's question unanswered. A
    /// device at its prompt is asking nothing, whatever came before it.
    ///
    /// A question is looked for `anywhere` in what arrived only where
    /// its answer is not the person's (a banner's key); one answered with
    /// a user name or a password is looked for on the line still open, the
    /// line a device asks on. A notice that names a user or a password is
    /// not the question, and neither was typed at it.
    async fn question_or_prompt(
        &mut self,
        questions: &[&str],
        anywhere: bool,
        deadline: Instant,
        quiet: Option<Duration>,
        what: &str,
    ) -> Result<Option<usize>, Trouble> {
        let first_by = quiet.map_or(deadline, |q| deadline.min(Instant::now() + q));
        let mut buf = Vec::new();
        loop {
            let until = if buf.is_empty() { first_by } else { deadline };
            buf.extend(self.chunk(until, what).await?);
            let open = text::open_line(&buf);
            if text::is_prompt(&open, &self.prompt) {
                return Ok(None);
            }
            let asked = if anywhere {
                let all = String::from_utf8_lossy(&buf);
                questions.iter().position(|q| all.contains(q))
            } else {
                questions.iter().position(|q| open.contains(q))
            };
            if asked.is_some() {
                return Ok(asked);
            }
            if buf.len() > MAX_REPLY_BYTES {
                return Err(Trouble::Failed(format!(
                    "neither a question nor a prompt came during {what}"
                )));
            }
        }
    }

    /// As [`Self::question_or_prompt`], for a device not yet known: the
    /// question of any of `banners`, anywhere in what arrived; or the
    /// question for a user name of any of `logins`, which counts only
    /// where it is all there is on the line still open. A user name is
    /// the person's: it is not typed at a notice that names a user, nor at
    /// a line that holds the question among other words.
    async fn asked_or_prompt(
        &mut self,
        banners: &[&str],
        logins: &[&str],
        deadline: Instant,
        what: &str,
    ) -> Result<Option<Asked>, Trouble> {
        let mut buf = Vec::new();
        loop {
            buf.extend(self.chunk(deadline, what).await?);
            let open = text::open_line(&buf);
            if text::is_prompt(&open, &self.prompt) {
                return Ok(None);
            }
            let waiting_on = open.trim();
            if let Some(which) = logins.iter().position(|q| waiting_on == q.trim()) {
                return Ok(Some(Asked::Login(which)));
            }
            let all = String::from_utf8_lossy(&buf);
            if let Some(which) = banners.iter().position(|q| all.contains(q)) {
                return Ok(Some(Asked::Banner(which)));
            }
            if buf.len() > MAX_REPLY_BYTES {
                return Err(Trouble::Failed(format!(
                    "neither a question nor a prompt came during {what}"
                )));
            }
        }
    }

    /// The prompt the device draws when a line is ended: the last text
    /// shaped like one in what arrives, on the line still open with
    /// nothing after it. The first read after a login holds the message of
    /// the day, and a line of it shaped like a prompt is not the prompt:
    /// taken as it, it could show a privilege the session does not have.
    ///
    /// Where a line end or text follows the last such line (a message the
    /// device printed just after its prompt), that line is taken once
    /// nothing more has come for [`PROMPT_SETTLE`], however much the
    /// device printed after it: the last such line is kept as more
    /// arrives, and is not lost once it is more than a search window back.
    async fn get_prompt(&mut self) -> Result<String, Trouble> {
        let deadline = Instant::now() + PROMPT_WAIT;
        self.write(Out::Return).await?;
        let mut buf = Vec::new();
        // The last line shaped like a prompt in all that arrived so far,
        // and how much of it has been searched for one.
        let mut passed: Option<String> = None;
        let mut searched = 0;
        loop {
            let until = match passed {
                Some(_) => deadline.min(Instant::now() + PROMPT_SETTLE),
                None => deadline,
            };
            match (self.chunk(until, "a line end").await, &passed) {
                (Ok(chunk), _) => buf.extend(chunk),
                (Err(Trouble::Timeout(_)), Some(line)) => {
                    let line = line.clone();
                    self.adopt(line.clone(), false);
                    return Ok(line);
                }
                (Err(t), _) => return Err(t),
            }
            if let Some(line) = text::waiting_prompt(&buf, &self.prompt) {
                self.adopt(line.clone(), false);
                return Ok(line);
            }
            if let Some(line) = text::last_prompt(&buf, searched, &self.prompt) {
                passed = Some(line);
            }
            searched = buf.len();
            if buf.len() > MAX_REPLY_BYTES {
                return Err(Trouble::Failed("no prompt came".into()));
            }
        }
    }

    /// One session step, if the vocabulary passes it. A step that holds
    /// its own line ends (VRP's `screen-width 256\ny\n\n`, answered with a
    /// question by some versions and not by others) is written as it is and
    /// the prompt found again, as scrapli_community's VRP driver does: no
    /// echo of it is waited for, and what it printed is not its reply.
    async fn step(&mut self, step: &str, wait: Duration) -> Result<String, Trouble> {
        let s = SessionStep::new(step).map_err(Trouble::Refused)?;
        if step.trim_end_matches('\n').contains('\n') {
            self.write(Out::Step(&s)).await?;
            self.get_prompt().await?;
            return Ok(String::new());
        }
        self.send_input(Out::Step(&s), step, wait).await
    }

    /// A step into or out of a context, which changes the prompt: its reply
    /// ends on the prompt's pattern, and the prompt it ends on is the
    /// session's from then on.
    async fn changing_step(&mut self, step: &str) -> Result<String, Trouble> {
        self.expect_change = true;
        let sent = self.step(step, STEP_WAIT).await;
        self.expect_change = false;
        sent
    }

    fn failed_when(&self) -> Vec<String> {
        strings(&self.spec["failed_when_contains"])
            .into_iter()
            .filter(|m| !m.is_empty())
            .collect()
    }

    /// A stall as a reply carries it: the phase, how much arrived, how
    /// long nothing had, and the last characters of what arrived with the
    /// login's secrets, configuration secrets and every line naming a
    /// secret masked, as a kept reply is. A line the kept end starts in
    /// the middle of is dropped, so no value is kept without its label.
    fn stall_record(&self, s: &Stalled) -> Value {
        let mut text = text::decoded(&s.seen);
        if s.bytes > s.seen.len() {
            text = text
                .split_once('\n')
                .map(|(_, rest)| rest.to_string())
                .unwrap_or_default();
        }
        let masked = self.password.masked(&self.secret.masked(&text));
        let safe = corelens_discover::support::redact(&crate::scrub::scrub(&masked), &[]);
        let safe = safe.trim_end();
        let n = safe.chars().count();
        let tail: String = safe
            .chars()
            .skip(n.saturating_sub(STALL_TAIL_CHARS))
            .collect();
        let tail = tail.trim_start_matches('\n');
        json!({
            "phase": s.phase,
            "bytes": s.bytes,
            "quiet_ms": u64::try_from(s.quiet.as_millis()).unwrap_or(u64::MAX),
            "tail": tail,
        })
    }

    /// Whether a session whose command timed out waiting in silence for
    /// its prompt still answers, so it can carry on rather than be closed
    /// and logged into again: a line end brings its own prompt back (after
    /// whatever was left of the reply), and a second line end brings it
    /// back with nothing else, which shows nothing more is arriving. Only
    /// line ends are sent, within [`CARRY_ON_WAIT`] all told. Never tried
    /// where the session's own prompt is not known: what came next could
    /// not be told from the end of the reply that stalled.
    async fn carries_on_after(&mut self, stall: &Stalled) -> bool {
        if stall.phase != "prompt" {
            return false;
        }
        let Some(own) = self.next_prompt() else {
            return false;
        };
        tokio::time::timeout(CARRY_ON_WAIT, self.answers_twice(&own))
            .await
            .unwrap_or(false)
    }

    async fn answers_twice(&mut self, own: &str) -> bool {
        let deadline = Instant::now() + CARRY_ON_WAIT;
        if self.write(Out::Return).await.is_err() || self.read_to(own, deadline).await.is_none() {
            return false;
        }
        if self.write(Out::Return).await.is_err() {
            return false;
        }
        self.read_to(own, deadline)
            .await
            .is_some_and(|again| text::only_prompt(&again, own))
    }

    /// What arrives until it ends on `own`, before `deadline`.
    async fn read_to(&mut self, own: &str, deadline: Instant) -> Option<Vec<u8>> {
        let mut buf = Vec::new();
        loop {
            buf.extend(self.chunk(deadline, "a line end").await.ok()?);
            if text::ends_on(&buf, own) {
                return Some(buf);
            }
            if buf.len() > MAX_REPLY_BYTES {
                return None;
            }
        }
    }

    /// The prompt changes noted since the last reply, for the next one.
    fn changes_said(&mut self) -> Option<Value> {
        let changes = std::mem::take(&mut self.prompt_changes);
        (!changes.is_empty()).then(|| {
            json!(changes
                .into_iter()
                .map(|(from, to)| json!({"from": from, "to": to}))
                .collect::<Vec<_>>())
        })
    }

    /// The line of `reply` that refuses what was typed, if one does: one
    /// of the catalog's `failed_when_contains`, or the words an account
    /// allowed only some commands is answered with.
    fn refusal(&self, reply: &str) -> Option<String> {
        let failed_when = self.failed_when();
        reply
            .lines()
            .map(str::trim)
            .find(|line| {
                let lower = line.to_ascii_lowercase();
                failed_when.iter().any(|m| line.contains(m.as_str()))
                    || NOT_ALLOWED.iter().any(|w| lower.contains(w))
            })
            .map(|line| line.chars().take(120).collect())
    }

    /// An opening step (`on_open`, `paging.off`), and its reply checked:
    /// a refusal is noted for the open reply and the session goes on, its
    /// replies read page by page if paging stayed on.
    async fn opening_step(&mut self, step: &str) -> Result<(), Trouble> {
        let reply = self.step(step, STEP_WAIT).await?;
        if let Some(line) = self.refusal(&reply) {
            self.refused_steps.push((step.trim_end().to_string(), line));
        }
        Ok(())
    }

    /// One command's reply and whether it holds one of `failed_when`.
    async fn send(
        &mut self,
        cmd: &Allowed,
        wait: Duration,
        failed_when: &[String],
    ) -> Result<(String, bool), Trouble> {
        let out = if self.answers_more {
            let started = Instant::now();
            self.write(Out::Command(cmd)).await?;
            self.read_until_input(cmd.as_str(), wait).await?;
            self.write(Out::Return).await?;
            let mut patience = Patience::new(wait, started);
            let prompt = Arc::clone(&self.prompt);
            let reply = self.paged_reply(&prompt);
            let what = format!("{:?}", cmd.as_str());
            self.read_paged(reply, Paged::More, &[], &mut patience, &what)
                .await?
        } else {
            self.send_input(Out::Command(cmd), cmd.as_str(), wait)
                .await?
        };
        let failed = failed_when.iter().any(|m| out.contains(m.as_str()));
        Ok((out, failed))
    }

    /// A command the session itself sends (a context or paging probe):
    /// through the allowlist like any other.
    async fn run_raw(&mut self, cmd: &str, wait: Duration) -> Result<String, Trouble> {
        let allowed = check(cmd).map_err(Trouble::Refused)?;
        Ok(self.send(&allowed, wait, &[]).await?.0)
    }

    // ------------------------------------------------------------ privilege

    /// Reach the catalog's `default_privilege`, escalating as its levels say.
    async fn acquire_privilege(&mut self) -> Result<(), Trouble> {
        let Some(desired) = self.spec.get("default_privilege").and_then(text_of) else {
            return Ok(());
        };
        let levels = levels_of(&self.spec);
        if !levels.iter().any(|l| l.name == desired) {
            return Ok(());
        }
        let mut gave_secret = false;
        for _ in 0..=(levels.len() * 2) {
            let prompt = self.get_prompt().await?;
            let mut matching = Vec::new();
            for l in &levels {
                let pattern = self
                    .patterns
                    .get("mi", &l.pattern)
                    .map_err(Trouble::Failed)?;
                if text::found(&pattern, &prompt) {
                    matching.push(l.name.clone());
                }
            }
            let Some(first) = matching.first().cloned() else {
                return Err(Trouble::Failed(format!(
                    "the prompt {prompt:?} is none of the catalog's privilege levels"
                )));
            };
            let current = if matching.contains(&desired) {
                desired.clone()
            } else {
                first
            };
            if current == desired {
                return Ok(());
            }
            if gave_secret {
                return Err(self.secret_not_taken(&desired, ""));
            }
            // The level above `current` on the way to `desired`.
            let mut next = levels.iter().find(|l| l.name == desired).cloned();
            while let Some(n) = &next {
                if n.previous.as_deref() == Some(current.as_str()) {
                    break;
                }
                next = n
                    .previous
                    .as_ref()
                    .and_then(|p| levels.iter().find(|l| &l.name == p))
                    .cloned();
            }
            let Some(next) = next else {
                return Err(Trouble::Failed(format!(
                    "the catalog has no way from {current} to {desired}"
                )));
            };
            let previous = levels
                .iter()
                .find(|l| l.name == current)
                .cloned()
                .expect("current is one of the levels");
            gave_secret = self.escalate(&next, &previous).await?;
        }
        Err(Trouble::Failed(format!("could not reach {desired}")))
    }

    /// One step up to `level` from `previous`. Whether the secret was typed.
    async fn escalate(&mut self, level: &Level, previous: &Level) -> Result<bool, Trouble> {
        let Some(escalate) = level.escalate.clone() else {
            return Err(Trouble::Failed(format!(
                "the catalog gives no way into {}",
                level.name
            )));
        };
        let step = SessionStep::new(&escalate).map_err(Trouble::Refused)?;
        if !level.escalate_auth {
            self.expect_change = true;
            let sent = self
                .send_input(Out::Step(&step), &escalate, STEP_WAIT)
                .await;
            self.expect_change = false;
            sent?;
            return Ok(false);
        }
        let deadline = Instant::now() + STEP_WAIT;
        let ask = self
            .patterns
            .get("mi", level.escalate_prompt.as_deref().unwrap_or("assword"))
            .map_err(Trouble::Failed)?;
        let done = [
            self.patterns
                .get("mi", &level.pattern)
                .map_err(Trouble::Failed)?,
            self.patterns
                .get("mi", &previous.pattern)
                .map_err(Trouble::Failed)?,
        ];
        self.write(Out::Step(&step)).await?;
        self.read_until_input(&escalate, STEP_WAIT).await?;
        self.write(Out::Return).await?;
        let user_name = self
            .patterns
            .get("mi", USER_NAME_QUESTION)
            .map_err(Trouble::Failed)?;
        // The secret is typed only where the device asks for it: on the
        // line it has left open, and not where that line is a prompt. A
        // line that has ended is something the device said (a notice
        // about the password, in a packet of its own before the prompt),
        // and typed after it the secret would be a command at that
        // prompt, echoed and kept in the device's history.
        //
        // A question ends in a colon. A line the question's pattern
        // matches that does not may be such a notice, cut by the end of a
        // packet before its line end: it is the question only once
        // nothing has followed it for [`PROMPT_SETTLE`].
        let what = format!("{escalate:?}");
        let mut buf = Vec::new();
        loop {
            let open = text::open_line(&buf);
            // Nor where it asks for a user name, whatever the catalog's
            // question matches: that line is echoed and may be logged.
            if text::found(&user_name, &open) {
                return Err(Trouble::Failed(format!("{escalate:?} asked for a user name before its password; the secret is not typed there, so {} stays unprivileged", self.host)));
            }
            let at_prompt = done.iter().any(|p| text::is_prompt(&open, p));
            let asked = !at_prompt && text::found(&ask, &open);
            if asked && open.trim_end().ends_with(':') {
                break;
            }
            if !asked {
                // A prompt, waited at or passed: the device asked nothing.
                let window = text::search_window(&buf);
                if done.iter().any(|p| text::found(p, &window)) {
                    return Ok(false);
                }
            }
            if buf.len() > MAX_REPLY_BYTES {
                return Err(Trouble::Failed(format!(
                    "more than {} MB arrived after {what} with no prompt",
                    MAX_REPLY_BYTES / (1024 * 1024)
                )));
            }
            let until = if asked {
                deadline.min(Instant::now() + PROMPT_SETTLE)
            } else {
                deadline
            };
            match self.chunk(until, &what).await {
                Ok(chunk) => buf.extend(chunk),
                Err(Trouble::Timeout(_)) if asked => break,
                Err(t) => return Err(t.during("prompt", &buf, buf.len())),
            }
        }
        let secret = self.secret.clone();
        self.write(Out::Secret(&secret)).await?;
        self.write(Out::Return).await?;
        self.after_secret(&ask, &done, deadline, &level.name)
            .await?;
        Ok(true)
    }

    /// What the device says once the secret is typed, read until it draws
    /// one of `done`, the prompt of the level asked for or of the one
    /// before.
    ///
    /// A device that asks for the secret again has refused it (IOS and the
    /// ASA ask three times before they say so): that is the answer `auth`,
    /// and nothing more is typed. Waited out, it was a timeout, which a
    /// run tries again, typing the same secret at each try. The question
    /// counts only on the line still open, and only once nothing has
    /// followed it for [`PROMPT_SETTLE`]: one that was still arriving when
    /// the secret was typed has a prompt after it by then.
    async fn after_secret(
        &mut self,
        ask: &Regex,
        done: &[Arc<Regex>],
        deadline: Instant,
        level: &str,
    ) -> Result<(), Trouble> {
        // Whether the device waits on the question: it is on the line
        // still open, and that line is not a prompt the question's own
        // pattern happens to match.
        let asks = |buf: &[u8]| {
            let open = text::open_line(buf);
            text::found(ask, &open) && !done.iter().any(|p| text::is_prompt(&open, p))
        };
        let mut buf = Vec::new();
        loop {
            let asked_again = asks(&buf);
            let until = if asked_again {
                deadline.min(Instant::now() + PROMPT_SETTLE)
            } else {
                deadline
            };
            match self.chunk(until, "the secret").await {
                Ok(chunk) => buf.extend(chunk),
                Err(Trouble::Timeout(_)) if asked_again => {
                    return Err(self.secret_not_taken(
                        level,
                        ": it asked for it again, and it was not typed a second time",
                    ))
                }
                Err(t) => return Err(t.during("prompt", &buf, buf.len())),
            }
            if !asks(&buf) {
                let window = text::search_window(&buf);
                if done.iter().any(|p| text::found(p, &window)) {
                    return Ok(());
                }
            }
            if buf.len() > MAX_REPLY_BYTES {
                return Err(Trouble::Failed(format!(
                    "more than {} MB arrived after the secret with no prompt",
                    MAX_REPLY_BYTES / (1024 * 1024)
                )));
            }
        }
    }

    /// The device did not take what was typed for `level`; `more` says how it
    /// was told. Where the run was given no enable password, that is what is
    /// wrong, and not one it typed.
    fn secret_not_taken(&self, level: &str, more: &str) -> Trouble {
        Trouble::Secret(if self.enable_given {
            format!("{} did not accept the secret for {level}{more}", self.host)
        } else {
            format!("{} asks for an enable password for {level} and none was given: the login's own password is not it", self.host)
        })
    }

    // --------------------------------------------------------------- paging

    async fn disable_paging(&mut self) -> Result<(), Trouble> {
        let paging = self.spec.get("paging").cloned().unwrap_or(Value::Null);
        let Some(check) = paging
            .get("check")
            .filter(|c| c.get("cmd").and_then(Value::as_str).is_some())
            .cloned()
        else {
            return Ok(());
        };
        let in_global = check
            .get("in_global")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && self.has_contexts;
        if in_global {
            self.enter_global().await?;
        }
        let out = self
            .run_raw(check["cmd"].as_str().unwrap_or_default(), STEP_WAIT)
            .await?;
        let m = self
            .patterns
            .get(
                "m",
                check.get("match").and_then(Value::as_str).unwrap_or("$^"),
            )
            .map_err(Trouble::Failed)?;
        self.original_paging = m
            .captures(&out)
            .ok()
            .flatten()
            .and_then(|c| c.get(1).map(|g| g.as_str().to_string()));
        if self.original_paging.as_deref() != check.get("want").and_then(Value::as_str) {
            for s in strings(&paging["off"]) {
                self.opening_step(&s).await?;
            }
        }
        if in_global {
            self.leave_context().await?;
        }
        Ok(())
    }

    async fn restore_paging(&mut self) -> Result<(), Trouble> {
        let paging = self.spec.get("paging").cloned().unwrap_or(Value::Null);
        let Some(check) = paging.get("check").cloned() else {
            return Ok(());
        };
        let Some(original) = self.original_paging.clone() else {
            return Ok(());
        };
        if Some(original.as_str()) == check.get("want").and_then(Value::as_str) {
            return Ok(());
        }
        let in_global = check
            .get("in_global")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && self.has_contexts;
        if in_global {
            self.enter_global().await?;
        }
        for s in strings(&paging["restore"]) {
            self.step(&s.replace("{original}", &original), STEP_WAIT)
                .await?;
        }
        if in_global {
            self.leave_context().await?;
        }
        Ok(())
    }

    // ------------------------------------------------------------- contexts

    async fn detect_contexts(&mut self) -> Result<(), Trouble> {
        let Some(ctx) = self.spec.get("contexts").filter(|c| c.is_object()).cloned() else {
            return Ok(());
        };
        self.context_kind = ctx.get("kind").and_then(text_of);
        let Some(cmd) = ctx.pointer("/detect/cmd").and_then(text_of) else {
            return Ok(());
        };
        let out = self.run_raw(&cmd, STEP_WAIT).await?;
        let detect = self
            .patterns
            .get(
                "m",
                ctx.pointer("/detect/match")
                    .and_then(Value::as_str)
                    .unwrap_or("$^"),
            )
            .map_err(Trouble::Failed)?;
        if !text::found(&detect, &out) {
            return Ok(());
        }
        self.has_contexts = true;
        if let Some(cmd) = ctx.pointer("/list/cmd").and_then(text_of) {
            let out = self.run_raw(&cmd, STEP_WAIT).await?;
            let list = self
                .patterns
                .get(
                    "m",
                    ctx.pointer("/list/match")
                        .and_then(Value::as_str)
                        .unwrap_or("$^"),
                )
                .map_err(Trouble::Failed)?;
            let mut names: Vec<String> = list
                .captures_iter(&out)
                .flatten()
                .filter_map(|c| {
                    c.get(1)
                        .or_else(|| c.get(0))
                        .map(|m| m.as_str().to_string())
                })
                .collect();
            names.sort();
            names.dedup();
            self.contexts = names;
        }
        Ok(())
    }

    async fn enter_global(&mut self) -> Result<(), Trouble> {
        for s in strings(
            self.spec
                .pointer("/contexts/enter_global")
                .unwrap_or(&Value::Null),
        ) {
            self.changing_step(&s).await?;
        }
        self.current_context = Some("global".into());
        Ok(())
    }

    async fn leave_context(&mut self) -> Result<(), Trouble> {
        if self.current_context.is_none() {
            return Ok(());
        }
        for s in strings(self.spec.pointer("/contexts/leave").unwrap_or(&Value::Null)) {
            self.changing_step(&s).await?;
        }
        self.current_context = None;
        if self
            .spec
            .pointer("/contexts/reprompt")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            self.get_prompt().await?;
        }
        Ok(())
    }

    /// Enter a context, `global`, or the system level (`None`). The
    /// context's name for the reply.
    async fn switch(&mut self, name: Option<&str>) -> Result<Option<String>, Trouble> {
        let Some(ctx) = self.spec.get("contexts").filter(|c| c.is_object()).cloned() else {
            return Err(Trouble::Unsupported(format!("{} has no contexts", self.os)));
        };
        self.leave_context().await?;
        let name = match name {
            None | Some("") | Some("system") => return Ok(None),
            Some(n) => n.to_string(),
        };
        if name == "global" {
            self.enter_global().await?;
            return Ok(Some(name));
        }
        // Only a context the device listed: on FortiOS `edit` would make one.
        if self.has_contexts && !self.contexts.contains(&name) {
            return Err(Trouble::Unsupported(format!(
                "no {} named {name:?}",
                self.context_kind.clone().unwrap_or_default()
            )));
        }
        let kind = ctx
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("context")
            .to_string();
        for s in strings(&ctx["enter"]) {
            self.changing_step(&fill(&s, &name, &kind)).await?;
        }
        self.current_context = Some(name.clone());
        if ctx
            .get("reprompt")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            self.get_prompt().await?;
        }
        Ok(Some(name))
    }

    // ---------------------------------------------------------------- login

    /// `login`: a device that asks again for the user name and the
    /// password once the SSH session is up (AireOS answers any SSH login
    /// and draws `User:` in its shell). Each is typed only when the device
    /// waits on its question, on the line still open; a device that shows
    /// its prompt instead asked for nothing. A user name asked for again
    /// after the password is a refused login, and none is tried again.
    async fn shell_login(&mut self) -> Result<(), Trouble> {
        let login = self.spec.get("login").cloned().unwrap_or(Value::Null);
        let (Some(user_q), Some(pass_q)) = (
            login.get("username_prompt").and_then(text_of),
            login.get("password_prompt").and_then(text_of),
        ) else {
            return Ok(());
        };
        let deadline = Instant::now() + PROMPT_WAIT;
        if self
            .question_or_prompt(&[&user_q], false, deadline, None, "the login")
            .await?
            .is_none()
        {
            return Ok(());
        }
        self.answer_shell_login(&user_q, &pass_q, deadline).await
    }

    /// The user name typed at a shell login's question, which the device
    /// is waiting on, then the password once its own question is shown,
    /// each on the line still open. The user name asked for again after
    /// the password is a refused login.
    async fn answer_shell_login(
        &mut self,
        user_q: &str,
        pass_q: &str,
        deadline: Instant,
    ) -> Result<(), Trouble> {
        let user = LoginName::new(&self.user).map_err(Trouble::Auth)?;
        self.write(Out::User(&user)).await?;
        self.write(Out::Return).await?;
        if self
            .question_or_prompt(&[pass_q], false, deadline, None, "the login")
            .await?
            .is_none()
        {
            return Ok(());
        }
        let password = self.password.clone();
        self.write(Out::Secret(&password)).await?;
        self.write(Out::Return).await?;
        match self
            .question_or_prompt(&[user_q], false, deadline, None, "the login")
            .await?
        {
            Some(_) => Err(Trouble::Auth(format!(
                "{} did not accept the login",
                self.host
            ))),
            None => Ok(()),
        }
    }

    /// `banner`: a notice the device has answered in its shell before it
    /// draws its prompt. The catalog's question is waited for as long as
    /// the device goes on drawing ([`BANNER_WAIT`]; a line of the notice
    /// shaped like a prompt does not end the wait), and the answer is
    /// typed only once the question has come:
    ///
    /// - FortiOS's post-login banner gets the catalog's answer, a key and
    ///   no line. Typed with no question shown, it would be the start of
    ///   the first command.
    /// - A banner with no answer (ProCurve's "Press any key to continue")
    ///   gets a line end, once the notice is drawn: a switch that throws
    ///   away what was typed before it asked would wait for a key that
    ///   never comes. Where neither the notice nor the prompt came, the
    ///   line end is typed all the same, as the key of a notice in other
    ///   words.
    /// - A device already at its prompt gets nothing.
    /// - An answer the session vocabulary does not pass is not one typed
    ///   in a shell (PAN-OS's is given at the SSH login: `login_banner`)
    ///   and is never typed here.
    async fn answer_banner(&mut self) -> Result<(), Trouble> {
        let Some(banner) = self.spec.get("banner").filter(|b| b.is_object()).cloned() else {
            return self.answer_a_known_banner().await;
        };
        let Some(question) = banner.get("prompt").and_then(text_of) else {
            return self.write(Out::Return).await;
        };
        let answer = match banner.get("answer").and_then(text_of) {
            None => None,
            Some(answer) => match SessionStep::new(&answer) {
                Ok(step) => Some(step),
                Err(_) => return Ok(()),
            },
        };
        // A device whose prompt the login read is asking nothing if it
        // sends nothing. One reached over SSH from here has drawn nothing
        // yet: silent for a second, it may be slow to start, and given up
        // on then its question came to no one (and a banner with no
        // answer got its line end before the notice was drawn).
        let quiet = self.prompt_read_at_login.then_some(BANNER_QUIET);
        let asked = self
            .question_or_prompt(
                &[&question],
                true,
                Instant::now() + BANNER_WAIT,
                quiet,
                "the banner",
            )
            .await;
        match (asked, answer) {
            (Ok(Some(_)), Some(answer)) => self.write(Out::Step(&answer)).await,
            (Ok(Some(_)), None) | (Err(Trouble::Timeout(_)), None) => self.write(Out::Return).await,
            (Ok(None), _) | (Err(Trouble::Timeout(_)), Some(_)) => Ok(()),
            (Err(t), _) => Err(t),
        }
    }

    /// The banner of a device not yet known: the session opened to find
    /// out what a device is has no catalog, and is handed every catalog's
    /// `banner` (`banners`). The question of any of them is waited for as
    /// a catalog's own is, and answered with that one's answer: a key the
    /// session vocabulary passes, or a line end for a banner with none.
    /// Typed its first line end with the question unanswered, a FortiGate
    /// ended the session and was never identified.
    ///
    /// It is handed every catalog's `login` as well (`logins`): a device
    /// that asks for the user name again in its shell (an AireOS
    /// controller) is answered as its own catalog's session answers it
    /// ([`Self::shell_login`]). Typed a line end at that question, it drew
    /// no prompt, and the controller was never identified.
    ///
    /// Nothing is typed where no question came: the line end that asks
    /// for the prompt follows, and is the key of a notice in other words.
    /// A device whose prompt the login read (telnet, a hop) is asking
    /// nothing and is not waited on.
    async fn answer_a_known_banner(&mut self) -> Result<(), Trouble> {
        if self.prompt_read_at_login {
            return Ok(());
        }
        // Each question, and what it is answered with (`None`: a line
        // end). An answer the vocabulary does not pass is given at the
        // SSH login and never typed in a shell.
        let mut known: Vec<(String, Option<SessionStep>)> = Vec::new();
        for banner in known_banners(&self.spec) {
            let Some(question) = banner.get("prompt").and_then(text_of) else {
                continue;
            };
            match banner.get("answer").and_then(text_of) {
                None => known.push((question, None)),
                Some(answer) => {
                    if let Ok(step) = SessionStep::new(&answer) {
                        known.push((question, Some(step)));
                    }
                }
            }
        }
        let logins = known_logins(&self.spec);
        if known.is_empty() && logins.is_empty() {
            return Ok(());
        }
        let questions: Vec<&str> = known.iter().map(|(q, _)| q.as_str()).collect();
        let users: Vec<&str> = logins.iter().map(|(user, _)| user.as_str()).collect();
        let asked = self
            .asked_or_prompt(
                &questions,
                &users,
                Instant::now() + BANNER_WAIT,
                "the banner",
            )
            .await;
        match asked {
            Ok(Some(Asked::Banner(which))) => match &known[which].1 {
                Some(answer) => self.write(Out::Step(answer)).await,
                None => self.write(Out::Return).await,
            },
            Ok(Some(Asked::Login(which))) => {
                let (user_q, pass_q) = &logins[which];
                self.answer_shell_login(user_q, pass_q, Instant::now() + PROMPT_WAIT)
                    .await
            }
            Ok(None) | Err(Trouble::Timeout(_)) => Ok(()),
            Err(t) => Err(t),
        }
    }

    // ------------------------------------------------------------ lifecycle

    /// Everything after the SSH login: a login in the shell, the banner,
    /// privilege, paging, contexts.
    /// What stopped a preparation that ended in `t`, where the reply's
    /// status does not say it. The login was taken by then. A wait that
    /// ran out before the device had drawn a prompt was the device's way
    /// to its prompt. One that ran out after it was a command the
    /// preparation itself sent: the step into a privilege level, a paging
    /// step, the question that finds the device's contexts. A secret that
    /// was refused is not the login that was.
    fn stopped_by(&self, t: &Trouble) -> Option<&'static str> {
        match (t, &self.seen_prompt) {
            (Trouble::Timeout(_), None) => Some(crate::failure::NO_PROMPT),
            (Trouble::Timeout(_), Some(_)) => Some(crate::failure::COMMAND_TIMEOUT),
            (Trouble::Secret(_), _) if self.enable_given => Some(crate::failure::SECRET_REFUSED),
            (Trouble::Secret(_), _) => Some(crate::failure::SECRET_MISSING),
            _ => None,
        }
    }

    async fn prepare(&mut self) -> Result<(), Trouble> {
        self.shell_login().await?;
        self.answer_banner().await?;
        if self.os == "generic" {
            // A line end and the prompt first, as scrapli's generic driver
            // opens: a switch still holding a notice for any key takes the
            // line end, not the start of the first command.
            self.get_prompt().await?;
            // The pass that recognises a device knows nothing of it yet;
            // most CLIs take this and the rest answer with an error, which
            // is ignored.
            let _ = self
                .step("terminal length 0", Duration::from_secs(10))
                .await;
        }
        self.acquire_privilege().await?;
        if self.seen_prompt.is_none() {
            // The prompt the device draws, before the first reply is
            // read: a reply then ends at once only on that prompt, and a
            // line of it that is merely shaped like a prompt is waited on.
            self.get_prompt().await?;
        }
        let on_open = strings(&self.spec["on_open"]);
        let steps = if on_open.is_empty() {
            strings(self.spec.pointer("/paging/off").unwrap_or(&Value::Null))
        } else {
            on_open
        };
        for s in steps {
            self.opening_step(&s).await?;
        }
        self.detect_contexts().await?;
        self.disable_paging().await
    }

    /// `on_close`'s steps, each written with no reply read, and each of
    /// `confirm`'s questions answered with its own answer when the device
    /// asks it. `confirm` is one `{prompt, answer}` or a list of them; a
    /// question is looked for only in what came after the last answer, so
    /// one answer is never given to another question.
    async fn on_close(&mut self) -> Result<(), Trouble> {
        let on_close = self.spec.get("on_close").cloned().unwrap_or(Value::Null);
        let (steps, confirm) = match &on_close {
            Value::Array(_) => (strings(&on_close), Value::Null),
            Value::Object(o) => (
                strings(o.get("steps").unwrap_or(&Value::Null)),
                o.get("confirm").cloned().unwrap_or(Value::Null),
            ),
            _ => (Vec::new(), Value::Null),
        };
        let confirms = match confirm {
            Value::Array(list) => list,
            Value::Null => Vec::new(),
            one => vec![one],
        };
        let mut questions = Vec::new();
        for c in &confirms {
            let (Some(question), Some(answer)) = (
                c.get("prompt").and_then(text_of),
                c.get("answer").and_then(Value::as_str),
            ) else {
                continue;
            };
            questions.push((
                question,
                SessionStep::new(answer).map_err(Trouble::Refused)?,
            ));
        }
        for s in steps {
            let step = SessionStep::new(&s).map_err(Trouble::Refused)?;
            self.write(Out::Step(&step)).await?;
            self.write(Out::Return).await?;
            if questions.is_empty() {
                continue;
            }
            let mut deadline = Instant::now() + CONFIRM_WAIT;
            let mut seen = Vec::new();
            while let Ok(c) = self.chunk(deadline, "closing").await {
                seen.extend(c);
                let text = String::from_utf8_lossy(&seen).into_owned();
                let Some((_, answer)) = questions.iter().find(|(q, _)| text.contains(q.as_str()))
                else {
                    continue;
                };
                self.write(Out::Step(answer)).await?;
                self.write(Out::Return).await?;
                seen.clear();
                deadline = Instant::now() + CONFIRM_WAIT;
            }
        }
        Ok(())
    }

    async fn close(mut self) {
        if self.dead.is_none() {
            // A device that went away is still closed.
            let _ = tokio::time::timeout(CLOSE_WAIT, async {
                let _ = self.leave_context().await;
                let _ = self.restore_paging().await;
                let _ = self.on_close().await;
            })
            .await;
        }
        close_link(self.device).await;
    }
}

/// One command typed on one of `sessions`. Where the device answered: the
/// reply so far (its status not yet said), the text of the answer, and
/// whether that text holds one of the catalog's refusals. Where it did
/// not: the reply that says why, whole.
///
/// A command that timed out takes the session with it, unless the session
/// showed that it still answers; so does a connection found closed. So
/// does a reply given up on (one that passed the size cap with no prompt):
/// the device is still printing, and the next command would read the rest
/// of this one's reply as its own. Each such reply says the session went
/// (`session_closed`, or the status `timeout`), so the run opens it again
/// instead of asking a session that is out of step or gone.
async fn command_on<L: Link>(
    sessions: &mut HashMap<String, Live<L>>,
    session: &str,
    cmd: &Allowed,
    timeout_ms: u64,
) -> (Reply, Option<(String, bool)>) {
    let base = Reply {
        id: Value::Null,
        session: Some(session.into()),
        cmd: Some(cmd.as_str().into()),
        ..Default::default()
    };
    let Some(live) = sessions.get_mut(session) else {
        return (
            Reply {
                status: "error".into(),
                error: Some("no such session".into()),
                ..base
            },
            None,
        );
    };
    let base = Reply {
        device: Some(live.host.clone()),
        ..base
    };
    if let Some(dead) = &live.dead {
        return (
            Reply {
                status: "error".into(),
                error: Some(dead.clone()),
                ..base
            },
            None,
        );
    }
    let started = Instant::now();
    let failed_when = live.failed_when();
    live.paged_unasked = false;
    let sent = live
        .send(cmd, Duration::from_millis(timeout_ms.max(1)), &failed_when)
        .await;
    let duration_ms = started.elapsed().as_millis() as u64;
    let mut extra = HashMap::new();
    // Which engine carried the command and read its reply.
    extra.insert("engine".to_string(), json!("rust"));
    if std::mem::take(&mut live.paged_unasked) {
        extra.insert("paged".to_string(), json!(true));
    }
    let mut kept = false;
    if let Err(Trouble::Timeout(s)) = &sent {
        extra.insert("stall".to_string(), live.stall_record(s));
        kept = live.carries_on_after(s).await;
    }
    if let Some(changes) = live.changes_said() {
        extra.insert("prompt_changed".to_string(), changes);
    }
    let mut base = Reply {
        duration_ms,
        extra,
        ..base
    };
    let not_answered = match sent {
        Ok((raw, refused)) => return (base, Some((raw, refused))),
        Err(Trouble::Timeout(_)) if kept => {
            // Its prompt came back, twice, with nothing between: the
            // command timed out, and the session carries on.
            base.extra.insert("session_kept".into(), json!(true));
            Reply {
                status: "timeout".into(),
                error: Some(
                    "timed out; its prompt came back after a line end, so the session is kept"
                        .into(),
                ),
                ..base
            }
        }
        Err(Trouble::Timeout(_)) => {
            // The session is closed with the command.
            if let Some(mut live) = sessions.remove(session) {
                live.dead = Some(format!(
                    "the session closed after {:?} timed out",
                    cmd.as_str()
                ));
                live.close().await;
            }
            Reply {
                status: "timeout".into(),
                error: Some("timed out; the session is closed".into()),
                ..base
            }
        }
        Err(Trouble::Closed(why)) => {
            // The connection is gone: the session goes with it, and the
            // reply says so, so the run can open it again rather than
            // ask every command after this one of a dead connection.
            if let Some(live) = sessions.remove(session) {
                close_link(live.device).await;
            }
            base.extra.insert("session_closed".into(), json!(true));
            let why = why.strip_prefix("connection lost: ").unwrap_or(&why);
            Reply {
                status: "error".into(),
                error: Some(format!("connection lost: {why}")),
                ..base
            }
        }
        Err(t) => {
            // The reply was given up on with the device still sending it.
            // The connection was not lost, and the reply does not say it
            // was; but the session is out of step with the device, so it
            // is closed, without the steps a session at its prompt types.
            if let Some(live) = sessions.remove(session) {
                close_link(live.device).await;
            }
            base.extra.insert("session_closed".into(), json!(true));
            Reply {
                status: "error".into(),
                error: Some(format!("{}; the session is closed", t.message())),
                ..base
            }
        }
    };
    (not_answered, None)
}

/// The Rust session engine: every session it has open, the patterns its
/// sessions compiled, and the template engine that reads replies.
pub struct RustSession {
    sessions: HashMap<String, Live>,
    patterns: Arc<Patterns>,
    templates: Arc<Engine>,
    /// The least the SSH banner, the channel and the shell are waited for.
    patience: Duration,
    /// How an SSH session asks whether the device is still there.
    keepalive: Keepalive,
    /// The host keys a hop is held to, and where the ones met on a hop are
    /// kept: the caller's own store, or one as old as this engine.
    host_keys: Arc<Mutex<HostKeyStore>>,
}

impl RustSession {
    pub fn new(templates: Arc<Engine>) -> RustSession {
        RustSession {
            sessions: HashMap::new(),
            patterns: Arc::new(Patterns::default()),
            templates,
            patience: PATIENCE,
            keepalive: Keepalive::ENGINE,
            host_keys: Arc::default(),
        }
    }

    /// The same engine holding the devices it hops to, from another
    /// device's prompt, to the keys in `host_keys`, where it keeps the ones
    /// it meets on a hop for the first time.
    pub fn with_host_keys(mut self, host_keys: Arc<Mutex<HostKeyStore>>) -> RustSession {
        self.host_keys = host_keys;
        self
    }

    /// What is remembered of `next` at `port`, for a hop to it from `via`:
    /// its own key, and the one the client there was shown.
    fn hop_keys(&self, next: &str, via: &str, port: u16) -> Vec<(String, String)> {
        let Ok(kept) = self.host_keys.lock() else {
            return Vec::new();
        };
        let from = hop_name(next, via);
        // A hop that finds nothing on the run's port goes to 22.
        [port, 22]
            .into_iter()
            .flat_map(|p| [(next, p), (from.as_str(), p)])
            .filter_map(|(name, p)| Some((host_id(name, p), kept.known(name, p)?)))
            .collect()
    }

    /// Keeps the keys a session met on its hops for the first time.
    fn keep_hop_keys(&self, session: &Mutex<HostKeyStore>, hops: &[String]) {
        let met = session
            .lock()
            .map(|mut s| s.take_newly_seen())
            .unwrap_or_default();
        let Ok(mut kept) = self.host_keys.lock() else {
            return;
        };
        for (name, port, key) in met {
            // One another session has kept since stays as it is.
            if hops.contains(&name) && kept.known(&name, port).is_none() {
                kept.remember(&name, port, &key);
            }
        }
    }

    /// The same engine waiting at least `patience`, rather than
    /// [`PATIENCE`], for a banner, a channel or a shell: for a test that
    /// cannot wait thirty seconds for a device that never answers.
    pub fn with_patience(mut self, patience: Duration) -> RustSession {
        self.patience = patience;
        self
    }

    /// The same engine asking a silent device whether it is still there
    /// every `interval` rather than every thirty seconds: for a test that
    /// cannot wait minutes for a connection to be found dead.
    pub fn with_keepalive(mut self, interval: Duration) -> RustSession {
        self.keepalive.interval = interval;
        self
    }

    /// The patterns this engine's sessions have compiled.
    pub fn patterns(&self) -> &Patterns {
        &self.patterns
    }

    /// Rows for `raw` under `parser`.
    fn rows(&self, parser: &str, also: &[String], raw: &str) -> Result<Vec<Value>, String> {
        match parser {
            "raw" | "none" | "regex" | "api" => Ok(Vec::new()),
            "json" | "xml" => crate::reply::carried(parser, raw),
            p if p.starts_with("textfsm:") => {
                if let Some(bad) = also.iter().find(|a| !a.starts_with("textfsm:")) {
                    return Err(format!("also: '{bad}' is not a textfsm template"));
                }
                let rows = self.templates.parse(&p["textfsm:".len()..], also, raw)?;
                Ok(rows.into_iter().map(Value::Object).collect())
            }
            p if p.starts_with("genie:") => {
                Err("genie is not bundled (only for a named gap)".into())
            }
            p => Err(format!("unknown parser '{p}'")),
        }
    }

    #[allow(clippy::too_many_arguments)] // one open, every part of it
    async fn open_session(
        &mut self,
        session: &str,
        host: &str,
        port: u16,
        os: &str,
        auth: &Auth,
        spec: &Value,
        connect_ms: u64,
        auth_ms: u64,
        known: Option<&str>,
        transport: &str,
        via: &[ViaHop],
    ) -> Reply {
        let answer = |status: &str, error: String| Reply {
            id: Value::Null,
            status: status.into(),
            session: Some(session.into()),
            error: Some(error),
            ..Default::default()
        };
        if self.sessions.contains_key(session) {
            return answer("error", "session already open".into());
        }
        // `ssh`, `ssh_legacy` (the older algorithms too) or `telnet`: the
        // caller's choice, by its policy. Nothing here falls back to another.
        let legacy = match transport {
            "ssh" => Some(false),
            "ssh_legacy" => Some(true),
            "telnet" => None,
            other => return answer("error", format!("unknown transport {other:?}")),
        };
        if legacy.is_none() && !via.is_empty() {
            return answer("error", "a hop starts with an SSH session".into());
        }
        // A jump server first, reached by its tunnel; the devices typed on
        // after it, if any.
        let (jump, via) = match via.split_first() {
            Some((first, rest)) if first.is_jump_server() => (Some(first), rest),
            _ => (None, via),
        };
        if via.iter().any(ViaHop::is_jump_server) {
            return answer(
                "refused",
                "only the first device a session goes through may be a jump server".into(),
            );
        }
        let bastion = jump.and_then(|j| {
            let login = &j.jump_login.as_ref()?.0;
            Some(Bastion {
                host: j.host.clone(),
                port: j.port,
                credentials: Credentials {
                    username: login.username.clone(),
                    password: Secret::new(login.password.clone()),
                    enable_password: None,
                },
            })
        });
        if jump.is_some_and(|j| {
            j.jump_login
                .as_ref()
                .is_some_and(|l| l.0.private_key.as_deref().is_some_and(|k| !k.is_empty()))
        }) {
            return answer(
                "unsupported",
                "the session engine does not log in to a jump server with a key yet".into(),
            );
        }
        if auth.private_key.as_deref().is_some_and(|k| !k.is_empty()) {
            return answer(
                "unsupported",
                "the session engine does not log in with a key yet".into(),
            );
        }
        let prompt_text = prompt_pattern(spec);
        let prompt = match self.patterns.get("mi", &prompt_text) {
            Ok(p) => p,
            Err(e) => return answer("error", format!("the catalog's prompt: {e}")),
        };
        let username = match spec
            .pointer("/login/username_suffix")
            .and_then(Value::as_str)
        {
            None => auth.username.clone(),
            Some(suffix) if is_login_option(suffix) => format!("{}{suffix}", auth.username),
            Some(_) => {
                return answer(
                    "error",
                    "the catalog's login.username_suffix is not a login option".into(),
                )
            }
        };
        let credentials = Credentials {
            username,
            password: Secret::new(auth.password.clone()),
            enable_password: auth.enable.clone().map(Secret::new),
        };
        // The banner, the channel and the shell: as long as the login, never under the floor.
        let patience = self.patience.max(Duration::from_millis(auth_ms));
        let options = |port: u16| SshOptions {
            port,
            connect_timeout: Duration::from_millis(connect_ms.max(1000)),
            auth_timeout: Duration::from_millis(auth_ms.max(1000)),
            refuse_windows: true,
            ..Default::default()
        };
        let mut extra: HashMap<String, Value> = HashMap::new();
        let device = match legacy {
            None => match TelnetDevice::connect_bare(
                host,
                port,
                &credentials,
                Duration::from_millis(connect_ms.max(1000)),
                patience,
            )
            .await
            {
                Ok(t) => {
                    extra.insert("host_key".into(), Value::Null);
                    extra.insert("host_key_first_seen".into(), json!(false));
                    Carrier::Telnet(Box::new(t))
                }
                Err(e @ SshError::AuthFailed { .. }) => return answer("auth", e.to_string()),
                Err(e) => {
                    let status = match e {
                        SshError::ConnectTimeout { .. } | SshError::CommandTimeout { .. } => {
                            "timeout"
                        }
                        _ => "error",
                    };
                    let mut refused = answer(status, e.to_string());
                    if let Some(word) = not_opened(&e) {
                        refused
                            .extra
                            .insert(crate::failure::NOT_OPENED.into(), json!(word));
                    }
                    return refused;
                }
            },
            Some(legacy) if via.is_empty() => {
                // Straight from here, or through a jump server's tunnel:
                // the device's own key checked here either way.
                let store = Arc::new(Mutex::new(HostKeyStore::from_pairs(
                    known
                        .map(|k| (host_id(host, port), k.to_string()))
                        .into_iter()
                        .chain(jump_key_pair(jump)),
                )));
                let handshake = Handshake {
                    legacy,
                    patience,
                    keepalive: Some(self.keepalive),
                    // This is the device the catalog describes: a notice
                    // it has accepted at its login gets the catalog's answer.
                    banners: login_banners(spec),
                };
                let connected = Device::open_for_engine(
                    host,
                    &credentials,
                    options(port),
                    Arc::clone(&store),
                    &handshake,
                    bastion.as_ref(),
                )
                .await;
                let device = match connected {
                    Ok(d) => d,
                    Err(e) => return ssh_refused(session, host, legacy, *e),
                };
                extra.insert(
                    "host_key".into(),
                    json!(store.lock().ok().and_then(|s| s.known(host, port))),
                );
                extra.insert("host_key_first_seen".into(), json!(known.is_none()));
                if let Some(j) = jump {
                    extra.insert("via".into(), json!([j.host.clone()]));
                    note_jump_key(&mut extra, &store, j);
                }
                note_algorithms(&mut extra, &device);
                Carrier::Ssh(Box::new(device))
            }
            Some(legacy) => {
                // Every hop command checked before anything is contacted.
                let mut nexts = Vec::new();
                for (i, link) in via.iter().enumerate() {
                    let (next, on) = via
                        .get(i + 1)
                        .map_or((host, port), |v| (v.host.as_str(), v.port));
                    if !is_a_hop(&link.hop_command, &auth.username, next, on) {
                        return answer(
                            "refused",
                            "a hop command must be one of the ssh forms Corelens builds".into(),
                        );
                    }
                    nexts.push((next.to_string(), on));
                }
                let first = &via[0];
                let jump_login = Credentials {
                    username: auth.username.clone(),
                    ..credentials.clone()
                };
                let store =
                    Arc::new(Mutex::new(HostKeyStore::from_pairs(
                        first
                            .known_host_key
                            .as_ref()
                            .map(|k| (host_id(&first.host, first.port), k.clone()))
                            .into_iter()
                            .chain(jump_key_pair(jump))
                            .chain(via.iter().zip(&nexts).flat_map(|(link, (next, on))| {
                                self.hop_keys(next, &link.host, *on)
                            })),
                    )));
                let hops: Vec<String> = via
                    .iter()
                    .zip(&nexts)
                    .map(|(link, (next, _))| hop_name(next, &link.host))
                    .collect();
                let handshake = Handshake {
                    legacy,
                    patience,
                    keepalive: Some(self.keepalive),
                    // The catalog describes the device at the far end, not
                    // this one: its notice is not answered here.
                    banners: Vec::new(),
                };
                // The first device typed on, straight from here or through
                // a jump server's tunnel.
                let connected = Device::open_for_engine(
                    &first.host,
                    &jump_login,
                    options(first.port),
                    Arc::clone(&store),
                    &handshake,
                    bastion.as_ref(),
                )
                .await;
                let mut device = match connected {
                    Ok(d) => d,
                    Err(e) => return ssh_refused(session, &first.host, legacy, *e),
                };
                note_algorithms(&mut extra, &device);
                let jump_key = store
                    .lock()
                    .ok()
                    .and_then(|s| s.known(&first.host, first.port));
                let mut from = match first_prompt(
                    &mut device,
                    &self.patterns,
                    Duration::from_millis(connect_ms + auth_ms),
                )
                .await
                {
                    Ok(p) => p,
                    Err(t) => {
                        close_link(device).await;
                        return answer(t.status(), t.message());
                    }
                };
                let password = Secret::new(auth.password.clone());
                let mut on_22: Vec<Value> = Vec::new();
                for (at, (link, (next, on))) in via.iter().zip(&nexts).enumerate() {
                    let landed = device
                        .hop_from(
                            &from,
                            link.hop_command.clone(),
                            *on,
                            &auth.username,
                            next,
                            &password,
                        )
                        .await;
                    if matches!(landed, Ok(HopPort::Usual)) {
                        on_22.push(json!([link.host, next, on]));
                    }
                    self.keep_hop_keys(&store, &hops);
                    if let Err(e) = landed {
                        close_link(device).await;
                        let status = match &e {
                            SshError::HostKeyChanged(_) => "host_key",
                            SshError::Hop { reason, .. }
                                if reason
                                    == corelens_discover::hop::HopError::Rejected.describe() =>
                            {
                                "auth"
                            }
                            SshError::Hop { reason, .. }
                                if reason.starts_with("no prompt came back") =>
                            {
                                "timeout"
                            }
                            _ => "error",
                        };
                        let why = match e {
                            SshError::Hop { reason, .. } => reason,
                            e => e.to_string(),
                        };
                        let mut refused = answer(status, format!("through {}: {why}", link.host));
                        // The device itself, and not one on the way to it.
                        if status == "host_key" && at + 1 == via.len() {
                            refused.extra.insert(FAR_KEY_REFUSED.into(), json!(true));
                        }
                        return refused;
                    }
                    from = device.prompt.text.clone();
                }
                // The far device's key was checked, or not, by the last
                // device's own client; there is none of it here to report.
                extra.insert("host_key".into(), Value::Null);
                extra.insert("host_key_first_seen".into(), json!(false));
                extra.insert(
                    "via".into(),
                    json!(jump
                        .into_iter()
                        .chain(via)
                        .map(|v| v.host.clone())
                        .collect::<Vec<_>>()),
                );
                if !on_22.is_empty() {
                    extra.insert(HOPS_ON_22.into(), json!(on_22));
                }
                extra.insert("via_host_key".into(), json!(jump_key));
                extra.insert(
                    "via_host_key_first_seen".into(),
                    json!(first.known_host_key.is_none()),
                );
                if let Some(j) = jump {
                    note_jump_key(&mut extra, &store, j);
                }
                Carrier::Ssh(Box::new(device))
            }
        };
        let answers_more = spec
            .pointer("/paging/answer_more")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || os == "generic";
        let enable = auth.enable.as_deref().filter(|e| !e.is_empty());
        let enable_given = enable.is_some();
        let secret = Hidden::new(enable.unwrap_or(&auth.password));
        // Telnet ends a line with a carriage return and a line feed.
        let ends = if matches!(device, Carrier::Telnet(_)) {
            "\r\n"
        } else {
            line_end(spec)
        };
        let mut live = Live {
            host: host.to_string(),
            os: os.to_string(),
            device,
            spec: spec.clone(),
            patterns: Arc::clone(&self.patterns),
            prompt,
            prompt_text,
            answers_more,
            secret,
            enable_given,
            user: auth.username.clone(),
            password: Hidden::new(&auth.password),
            line_end: ends,
            echo_twice: spec.get("prompt_echo_twice").is_some_and(|v| !v.is_null()),
            counts_commands: spec
                .get("prompt_counts_commands")
                .is_some_and(|v| !v.is_null()),
            contexts: Vec::new(),
            context_kind: None,
            has_contexts: false,
            original_paging: None,
            current_context: None,
            dead: None,
            cleaner: text::Cleaner::default(),
            last_heard: Instant::now(),
            paged_unasked: false,
            refused_steps: Vec::new(),
            seen_prompt: None,
            expect_change: false,
            prompt_changes: Vec::new(),
            prompt_read_at_login: legacy.is_none() || !via.is_empty(),
        };
        let prepared = live.prepare().await;
        let shown = match prepared {
            Ok(()) => live.get_prompt().await.unwrap_or_default(),
            Err(t) => {
                let stopped_by = live.stopped_by(&t);
                close_link(live.device).await;
                let mut refused = answer(t.status(), t.message());
                // The device's own SSH session was up: whatever stopped
                // the session after that, it speaks SSH.
                if legacy.is_some() && via.is_empty() {
                    refused.extra.insert("ssh_answered".into(), json!(true));
                }
                if let Some(word) = stopped_by {
                    refused
                        .extra
                        .insert(crate::failure::NOT_OPENED.into(), json!(word));
                }
                return refused;
            }
        };
        // The prompt the open reply gives is the one the session ends on;
        // how it got there while logging in is no change to report.
        live.prompt_changes.clear();
        extra.insert("prompt".into(), json!(shown));
        extra.insert("contexts".into(), json!(live.contexts));
        extra.insert("context_kind".into(), json!(live.context_kind));
        if !live.refused_steps.is_empty() {
            extra.insert(
                "steps_refused".into(),
                json!(live
                    .refused_steps
                    .iter()
                    .map(|(step, reply)| json!({"step": step, "reply": reply}))
                    .collect::<Vec<_>>()),
            );
        }
        if std::mem::take(&mut live.paged_unasked) {
            extra.insert("paged".into(), json!(true));
        }
        self.sessions.insert(session.to_string(), live);
        Reply {
            id: Value::Null,
            status: "ok".into(),
            session: Some(session.into()),
            device: Some(host.into()),
            extra,
            ..Default::default()
        }
    }

    async fn run_command(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Reply {
        let (base, answered) = command_on(&mut self.sessions, session, cmd, timeout_ms).await;
        let Some((raw, refused)) = answered else {
            return base;
        };
        if refused {
            return Reply {
                status: "unsupported".into(),
                raw,
                error: Some("rejected by device".into()),
                ..base
            };
        }
        match self.rows(parser, also, &raw) {
            Ok(rows) => Reply {
                status: "ok".into(),
                rows,
                raw,
                ..base
            },
            Err(e) => Reply {
                status: "parse_error".into(),
                raw,
                error: Some(e),
                ..base
            },
        }
    }

    async fn switch_context(&mut self, session: &str, name: Option<&str>) -> Reply {
        let base = Reply {
            id: Value::Null,
            session: Some(session.into()),
            ..Default::default()
        };
        let Some(live) = self.sessions.get_mut(session) else {
            return Reply {
                status: "error".into(),
                error: Some("no such session".into()),
                ..base
            };
        };
        let base = Reply {
            device: Some(live.host.clone()),
            ..base
        };
        if let Some(dead) = &live.dead {
            return Reply {
                status: "error".into(),
                error: Some(dead.clone()),
                ..base
            };
        }
        match live.switch(name).await {
            Ok(context) => Reply {
                status: "ok".into(),
                extra: [("context".to_string(), json!(context))]
                    .into_iter()
                    .collect(),
                ..base
            },
            Err(t) => Reply {
                status: t.status().into(),
                error: Some(t.message()),
                ..base
            },
        }
    }
}

impl CollectorSession for RustSession {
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
    ) -> Result<Reply, SessionError> {
        Ok(self
            .open_session(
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
            .await)
    }

    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SessionError> {
        Ok(self
            .run_command(session, cmd, parser, also, timeout_ms)
            .await)
    }

    async fn switch(
        &mut self,
        session: &str,
        _kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SessionError> {
        Ok(self.switch_context(session, name).await)
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SessionError> {
        let Some(live) = self.sessions.remove(session) else {
            return Ok(Reply {
                status: "error".into(),
                session: Some(session.into()),
                error: Some("no such session".into()),
                ..Default::default()
            });
        };
        let host = live.host.clone();
        live.close().await;
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            device: Some(host),
            ..Default::default()
        })
    }

    async fn quit(mut self) {
        for (_, live) in self.sessions.drain() {
            live.close().await;
        }
    }
}

/// The algorithms an SSH session agreed on, for the open reply: names
/// only, and whether any is one of the older ones.
/// What the key of `next`, as the client of `via` is shown it, is kept
/// under: the name a hop itself keeps it by.
fn hop_name(next: &str, via: &str) -> String {
    format!("{next} via {via}")
}

/// The key remembered for the jump server `jump`, as the store holds one.
fn jump_key_pair(jump: Option<&ViaHop>) -> Option<(String, String)> {
    let j = jump?;
    let key = j.known_host_key.as_ref()?;
    Some((host_id(&j.host, j.port), key.clone()))
}

/// The jump server's key in the open reply, for the caller to remember
/// under its own address when it is seen for the first time.
fn note_jump_key(extra: &mut HashMap<String, Value>, store: &Mutex<HostKeyStore>, jump: &ViaHop) {
    extra.insert(
        "jump_host_key".into(),
        json!(store
            .lock()
            .ok()
            .and_then(|s| s.known(&jump.host, jump.port))),
    );
    extra.insert(
        "jump_host_key_first_seen".into(),
        json!(jump.known_host_key.is_none()),
    );
}

fn note_algorithms(extra: &mut HashMap<String, Value>, device: &Device) {
    if let Some(n) = device.negotiated() {
        extra.insert("ssh_algorithms".into(), json!(n.to_string()));
        extra.insert("ssh_older_algorithms".into(), json!(n.older));
    }
}

/// Starts a Rust session engine: the template engine its replies are
/// read with is shared by every one it starts.
#[derive(Clone)]
pub struct RustStart {
    templates: Arc<Engine>,
    host_keys: Option<Arc<Mutex<HostKeyStore>>>,
}

impl RustStart {
    /// `templates_dir` holds the TextFSM templates (`resources/templates/ntc`).
    pub fn new(templates_dir: impl Into<PathBuf>) -> RustStart {
        RustStart::with_engine(Arc::new(Engine::new(templates_dir)))
    }

    /// Over an engine already made, so the templates it has compiled are
    /// shared with whatever else holds it.
    pub fn with_engine(templates: Arc<Engine>) -> RustStart {
        RustStart {
            templates,
            host_keys: None,
        }
    }

    /// Every engine it starts holds the devices it hops to to `host_keys`
    /// ([`RustSession::with_host_keys`]).
    pub fn with_host_keys(mut self, host_keys: Arc<Mutex<HostKeyStore>>) -> RustStart {
        self.host_keys = Some(host_keys);
        self
    }
}

impl StartSession for RustStart {
    type Session = RustSession;

    async fn start(&self) -> Result<RustSession, String> {
        let session = RustSession::new(Arc::clone(&self.templates));
        Ok(match &self.host_keys {
            Some(keys) => session.with_host_keys(Arc::clone(keys)),
            None => session,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connection that was never made is said beside the open reply's
    /// status by what kept it: nobody answered on the port, or the port
    /// refused. A device that answered and then went no further is not
    /// among them; its status says the rest.
    #[test]
    fn a_connection_never_made_says_whether_nobody_answered_or_the_port_refused() {
        let said = |e: SshError| {
            let reply = ssh_refused(
                "s",
                "192.0.2.7",
                false,
                NotOpened {
                    error: e,
                    ssh_answered: false,
                },
            );
            (
                reply.status.clone(),
                crate::failure::of_open(&reply),
                reply.error.unwrap_or_default(),
            )
        };
        let io = |kind: std::io::ErrorKind| SshError::Connect {
            host: "192.0.2.7".into(),
            port: 22,
            source: std::io::Error::from(kind),
        };
        let (status, failure, words) = said(SshError::ConnectTimeout {
            host: "192.0.2.7".into(),
            timeout: Duration::from_secs(8),
        });
        assert_eq!(
            (status.as_str(), failure.as_str()),
            ("timeout", "no_answer")
        );
        assert!(words.contains("did not answer within 8s"), "{words}");
        let (status, failure, _) = said(io(std::io::ErrorKind::ConnectionRefused));
        assert_eq!(
            (status.as_str(), failure.as_str()),
            ("error", "connection_refused")
        );
        let (status, failure, _) = said(io(std::io::ErrorKind::HostUnreachable));
        assert_eq!((status.as_str(), failure.as_str()), ("error", "no_answer"));
        // A name with no address: nothing was there to answer or not.
        let (status, failure, _) = said(SshError::Connect {
            host: "core-9.example.invalid".into(),
            port: 22,
            source: std::io::Error::other(
                "failed to lookup address information: Name or service not known",
            ),
        });
        assert_eq!(
            (status.as_str(), failure.as_str()),
            ("error", "name_unknown")
        );
        // It answered, and the login was not completed.
        let (status, failure, _) = said(SshError::AuthTimeout {
            host: "192.0.2.7".into(),
            timeout: Duration::from_secs(30),
        });
        assert_eq!(
            (status.as_str(), failure.as_str()),
            ("timeout", "login_timeout")
        );
        let (status, failure, _) = said(SshError::AuthFailed {
            host: "192.0.2.7".into(),
        });
        assert_eq!((status.as_str(), failure.as_str()), ("auth", "auth"));
    }

    /// A pattern is compiled once per engine, however many sessions ask for it.
    #[test]
    fn a_pattern_is_compiled_once_and_kept() {
        let p = Patterns::default();
        let a = p.get("mi", r"^[\w.\-@/:]{1,63}#\s*$").unwrap();
        let b = p.get("mi", r"^[\w.\-@/:]{1,63}#\s*$").unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(p.compiled(), 1);
        p.get("m", r"^[\w.\-@/:]{1,63}#\s*$").unwrap();
        assert_eq!(
            p.compiled(),
            2,
            "the same text with other flags is another pattern"
        );
        assert!(p.get("mi", "(unclosed").is_err());
        assert_eq!(p.compiled(), 2);
    }

    /// `prompt_pattern` wins; otherwise every privilege level's pattern; otherwise any CLI prompt.
    #[test]
    fn the_prompt_comes_from_the_catalog() {
        assert_eq!(prompt_pattern(&json!({"prompt_pattern": "[>#]"})), "[>#]");
        let both = prompt_pattern(
            &json!({"privilege_levels": {"exec": {"pattern": "^a>$"}, "privilege_exec": {"pattern": "^a#$"}}}),
        );
        assert_eq!(both, "(?:^a>$)|(?:^a#$)");
        assert_eq!(prompt_pattern(&json!({})), LOOSE_PROMPT);
    }

    #[test]
    fn a_context_s_name_fills_its_placeholder() {
        assert_eq!(fill("edit {vdom}", "root", "vdom"), "edit root");
        assert_eq!(
            fill("changeto context {ctx}", "CUST-A", "context"),
            "changeto context CUST-A"
        );
        assert_eq!(
            fill("set system setting target-vsys {vsys}", "vsys2", "vsys"),
            "set system setting target-vsys vsys2"
        );
    }
}
