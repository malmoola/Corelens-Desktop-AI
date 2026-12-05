//! The session's reading of each catalog `session:` key, against a
//! scripted console in memory: what it types, in what order, and what it
//! makes of what comes back. One test (or more) per key the session reads.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_discover::ssh::Received;
use serde_json::{json, Value};

use super::*;

const SECRET: &str = "FIXTURE-enable-secret";

/// A console that echoes what is typed, answers each line from a script,
/// asks for the enable secret where it has one, pages where it pages and
/// asks a question before it logs out where it has one. Every line typed
/// is recorded, the secret's too, so a test can say what reached the wire.
struct Console {
    prompt: String,
    replies: HashMap<String, String>,
    /// A line that changes the prompt (`enable`, `changeto context X`).
    prompts: HashMap<String, String>,
    /// The secret `enable` asks for, if it asks.
    enable_secret: Option<String>,
    enabled_prompt: String,
    awaiting_secret: bool,
    page_lines: Option<usize>,
    pages: VecDeque<String>,
    /// Asked after `logout`, answered `y` to close.
    logout_question: Option<String>,
    awaiting_confirm: bool,
    /// Asked after `logout`, before the log-out question, where the
    /// running configuration is unsaved. A `y` saves it.
    save_question: Option<String>,
    awaiting_save: bool,
    saved: Arc<Mutex<bool>>,
    typed: Arc<Mutex<Vec<String>>>,
    pending: String,
    out: VecDeque<Vec<u8>>,
    closed: bool,
}

impl Console {
    fn new(prompt: &str) -> Console {
        Console {
            prompt: prompt.into(),
            replies: HashMap::new(),
            prompts: HashMap::new(),
            enable_secret: None,
            enabled_prompt: prompt.into(),
            awaiting_secret: false,
            page_lines: None,
            pages: VecDeque::new(),
            logout_question: None,
            awaiting_confirm: false,
            save_question: None,
            awaiting_save: false,
            saved: Arc::default(),
            typed: Arc::default(),
            pending: String::new(),
            out: VecDeque::new(),
            closed: false,
        }
    }

    fn reply(mut self, cmd: &str, body: &str) -> Console {
        self.replies.insert(cmd.into(), body.into());
        self
    }

    fn typed(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.typed)
    }

    fn emit(&mut self, s: &str) {
        self.out.push_back(s.as_bytes().to_vec());
    }

    fn body(&mut self, body: &str) {
        let lines: Vec<&str> = body.lines().collect();
        match self.page_lines {
            Some(n) if lines.len() > n => {
                let mut chunks = lines.chunks(n).map(|c| c.join("\r\n") + "\r\n");
                let first = chunks.next().unwrap_or_default();
                self.pages = chunks.collect();
                self.emit(&format!("{first} --More-- "));
            }
            _ => {
                let text = if body.is_empty() { String::new() } else { lines.join("\r\n") + "\r\n" };
                let prompt = self.prompt.clone();
                self.emit(&format!("{text}{prompt}"));
            }
        }
    }

    fn line(&mut self, line: &str) {
        self.typed.lock().unwrap().push(line.to_string());
        if self.awaiting_secret {
            self.awaiting_secret = false;
            if Some(line) == self.enable_secret.as_deref() {
                self.prompt = self.enabled_prompt.clone();
                let p = self.prompt.clone();
                self.emit(&format!("\r\n{p}"));
            } else {
                let p = self.prompt.clone();
                self.emit(&format!("\r\n% Access denied\r\n\r\n{p}"));
            }
            return;
        }
        self.emit("\r\n");
        if self.awaiting_save {
            self.awaiting_save = false;
            if line == "y" {
                *self.saved.lock().unwrap() = true;
            }
            self.awaiting_confirm = true;
            let q = self.logout_question.clone().unwrap_or_default();
            self.emit(&q);
            return;
        }
        if self.awaiting_confirm {
            self.awaiting_confirm = false;
            if line == "y" {
                self.closed = true;
            } else {
                let p = self.prompt.clone();
                self.emit(&p);
            }
            return;
        }
        let command = line.trim();
        if command == "enable" && self.prompt != self.enabled_prompt {
            if self.enable_secret.is_some() {
                self.awaiting_secret = true;
                self.emit("Password: ");
            } else {
                self.prompt = self.enabled_prompt.clone();
                let p = self.prompt.clone();
                self.emit(&p);
            }
            return;
        }
        if command == "logout" && self.save_question.is_some() {
            self.awaiting_save = true;
            let q = self.save_question.clone().unwrap_or_default();
            self.emit(&q);
            return;
        }
        if command == "logout" && self.logout_question.is_some() {
            self.awaiting_confirm = true;
            let q = self.logout_question.clone().unwrap_or_default();
            self.emit(&q);
            return;
        }
        if command == "exit" || command == "logout" {
            self.closed = true;
            return;
        }
        if let Some(p) = self.prompts.get(command).cloned() {
            self.prompt = p;
        }
        let body = self.replies.get(command).cloned().unwrap_or_default();
        self.body(&body);
    }
}

impl Link for Console {
    async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.closed {
            return Err("the console is closed".into());
        }
        for b in bytes {
            if *b == b' ' && self.pending.is_empty() && (!self.pages.is_empty() || self.out.back().is_some_and(|o| o.ends_with(b" --More-- "))) {
                // The pager's key: the marker wiped, the next page drawn.
                let wipe = format!("{}{}{}", "\x08".repeat(10), " ".repeat(10), "\x08".repeat(10));
                match self.pages.pop_front() {
                    Some(page) if !self.pages.is_empty() => self.emit(&format!("{wipe}{page} --More-- ")),
                    Some(page) => {
                        let p = self.prompt.clone();
                        self.emit(&format!("{wipe}{page}{p}"));
                    }
                    None => {}
                }
                continue;
            }
            if *b == b'\n' {
                let line = std::mem::take(&mut self.pending);
                self.line(&line);
                continue;
            }
            self.pending.push(char::from(*b));
            if !self.awaiting_secret {
                self.out.push_back(vec![*b]);
            }
        }
        Ok(())
    }

    async fn next_bytes(&mut self, _wait: Duration) -> Received {
        match self.out.pop_front() {
            Some(d) => Received::Data(d),
            None if self.closed => Received::Closed,
            None => Received::Quiet,
        }
    }

    async fn close(self) {}
}

fn live(spec: Value, console: Console) -> Live<Console> {
    let patterns = Arc::new(Patterns::default());
    let prompt = patterns.get("mi", &prompt_pattern(&spec)).unwrap();
    let answers_more = spec.pointer("/paging/answer_more").and_then(Value::as_bool).unwrap_or(false);
    Live {
        host: "192.0.2.10".into(),
        os: "test".into(),
        device: console,
        spec,
        patterns,
        prompt,
        answers_more,
        secret: Hidden::new(SECRET),
        contexts: Vec::new(),
        context_kind: None,
        has_contexts: false,
        original_paging: None,
        current_context: None,
        dead: None,
    }
}

fn typed(t: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    t.lock().unwrap().clone()
}

/// What was typed, less the bare line ends that ask for a prompt.
fn said(t: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    typed(t).into_iter().filter(|l| !l.is_empty()).collect()
}

fn allowed(cmd: &str) -> Allowed {
    check(cmd).expect("the allowlist passes it")
}

fn ios() -> Value {
    json!({
        "privilege_levels": {
            "exec": {"pattern": r"^[\w.\-@/:]{1,63}>\s*$"},
            "privilege_exec": {"pattern": r"^[\w.\-@/:]{1,63}#\s*$", "escalate": "enable", "escalate_auth": true, "escalate_prompt": r"^(?:enable\s){0,1}password:\s?$", "previous": "exec"}
        },
        "default_privilege": "privilege_exec",
        "failed_when_contains": ["% Invalid input detected", "% Incomplete command"],
        "on_open": ["terminal length 0", "terminal width 512"],
        "on_close": ["exit"]
    })
}

fn ios_console() -> Console {
    let mut c = Console::new("SW1>");
    c.enabled_prompt = "SW1#".into();
    c.enable_secret = Some(SECRET.into());
    c
}

// ------------------------------------------------------------ prompt_pattern

/// `prompt_pattern`: the reply ends at the catalog's own prompt, which is
/// taken out of it.
#[tokio::test]
async fn prompt_pattern_ends_a_reply_and_is_taken_out_of_it() {
    let console = Console::new("FGT-1 # ").reply("get system status", "Version: FortiGate-100F v7.4.3\nHostname: FGT-1");
    let mut l = live(json!({"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]"}), console);
    let (out, failed) = l.send(&allowed("get system status"), Duration::from_secs(5), &[]).await.unwrap();
    assert_eq!(out, "Version: FortiGate-100F v7.4.3\nHostname: FGT-1");
    assert!(!failed);
}

/// No prompt in the time given is a timeout, not a reply.
#[tokio::test]
async fn a_prompt_that_never_comes_is_a_timeout() {
    let console = Console::new("odd-prompt> ").reply("show version", "x");
    let mut l = live(json!({"prompt_pattern": r"^never$"}), console);
    let e = l.send(&allowed("show version"), Duration::from_secs(1), &[]).await.unwrap_err();
    assert_eq!(e.status(), "timeout");
}

// ---------------------------------------------------- privilege_levels, escalate

/// `privilege_levels`, `default_privilege`, `escalate`, `escalate_auth`,
/// `escalate_prompt` and `previous`: from `>` the session types the
/// level's `escalate`, and the secret only once the device asks for it.
#[tokio::test]
async fn privilege_is_raised_with_escalate_and_the_secret_when_asked() {
    let console = ios_console();
    let t = console.typed();
    let mut l = live(ios(), console);
    l.acquire_privilege().await.unwrap();
    assert_eq!(said(&t), ["enable", SECRET]);
    assert_eq!(l.get_prompt().await.unwrap(), "SW1#");
}

/// A level already reached is not escalated again.
#[tokio::test]
async fn a_session_already_at_its_default_privilege_types_no_escalation() {
    let mut console = ios_console();
    console.prompt = "SW1#".into();
    let t = console.typed();
    let mut l = live(ios(), console);
    l.acquire_privilege().await.unwrap();
    assert!(said(&t).is_empty(), "{:?}", typed(&t));
}

/// `escalate_auth: false`: the escalation is typed and no secret follows.
#[tokio::test]
async fn escalate_without_escalate_auth_types_no_secret() {
    let mut spec = ios();
    spec["privilege_levels"]["privilege_exec"]["escalate_auth"] = json!(false);
    let mut console = ios_console();
    console.enable_secret = None;
    let t = console.typed();
    let mut l = live(spec, console);
    l.acquire_privilege().await.unwrap();
    assert_eq!(said(&t), ["enable"]);
}

/// `escalate_auth: true` and a device that does not ask: the secret is
/// never typed at a prompt, where it would be a command.
#[tokio::test]
async fn the_secret_is_not_typed_when_the_device_does_not_ask_for_it() {
    let mut console = ios_console();
    console.enable_secret = None;
    let t = console.typed();
    let mut l = live(ios(), console);
    l.acquire_privilege().await.unwrap();
    assert_eq!(said(&t), ["enable"]);
    assert!(!typed(&t).iter().any(|l| l.contains(SECRET)));
}

/// A refused secret is `auth`, and the secret is in no message.
#[tokio::test]
async fn a_refused_secret_is_auth_and_never_quoted() {
    let mut console = ios_console();
    console.enable_secret = Some("FIXTURE-another-secret".into());
    let mut l = live(ios(), console);
    let e = l.acquire_privilege().await.unwrap_err();
    assert_eq!(e.status(), "auth");
    assert!(!e.message().contains(SECRET), "{}", e.message());
    assert!(!format!("{e:?}").contains(SECRET));
}

/// No `default_privilege`: the session stays where it logged in.
#[tokio::test]
async fn no_default_privilege_means_no_escalation() {
    let mut spec = ios();
    spec.as_object_mut().unwrap().remove("default_privilege");
    let console = ios_console();
    let t = console.typed();
    let mut l = live(spec, console);
    l.acquire_privilege().await.unwrap();
    assert!(said(&t).is_empty());
}

/// An `escalate` outside the session vocabulary is refused and never typed.
#[tokio::test]
async fn an_escalate_outside_the_vocabulary_is_refused_and_not_typed() {
    let mut spec = ios();
    spec["privilege_levels"]["privilege_exec"]["escalate"] = json!("configure terminal");
    let console = ios_console();
    let t = console.typed();
    let mut l = live(spec, console);
    let e = l.acquire_privilege().await.unwrap_err();
    assert_eq!(e.status(), "refused");
    assert!(!typed(&t).iter().any(|l| l.contains("configure")));
}

// ------------------------------------------------------------------ on_open

/// `on_open`: its steps, in order, once privilege is reached.
#[tokio::test]
async fn on_open_steps_follow_the_escalation_in_order() {
    let console = ios_console();
    let t = console.typed();
    let mut l = live(ios(), console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["enable", SECRET, "terminal length 0", "terminal width 512"]);
}

/// A step outside the session vocabulary stops the session before it is typed.
#[tokio::test]
async fn an_on_open_step_outside_the_vocabulary_is_refused_and_not_typed() {
    let mut spec = ios();
    spec["on_open"] = json!(["terminal length 0", "write memory"]);
    let console = ios_console();
    let t = console.typed();
    let mut l = live(spec, console);
    let e = l.prepare().await.unwrap_err();
    assert_eq!(e.status(), "refused");
    assert_eq!(said(&t), ["enable", SECRET, "terminal length 0"]);
}

/// The pass that recognises a device types `terminal length 0` first.
#[tokio::test]
async fn the_generic_pass_asks_for_no_paging_first() {
    let console = Console::new("SW1#");
    let t = console.typed();
    let mut l = live(json!({}), console);
    l.os = "generic".into();
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["terminal length 0"]);
}

// ------------------------------------------------------------------- paging

/// `paging.off`, where the catalog has no `on_open`.
#[tokio::test]
async fn paging_off_is_typed_where_there_is_no_on_open() {
    let mut spec = ios();
    spec.as_object_mut().unwrap().remove("on_open");
    spec["paging"] = json!({"off": ["terminal length 0"]});
    let mut console = ios_console();
    console.prompt = "SW1#".into();
    let t = console.typed();
    let mut l = live(spec, console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["terminal length 0"]);
}

fn checked_paging(original: &str) -> (Value, Console) {
    let spec = json!({
        "prompt_pattern": r"^\(\w+\) >$",
        "on_open": ["terminal length 0"],
        "paging": {
            "check": {"cmd": "show paging", "match": r"^Paging: (\w+)", "want": "disable"},
            "off": ["config paging disable"],
            "restore": ["config paging {original}"]
        },
        "on_close": ["logout"]
    });
    let console = Console::new("(WLC) >").reply("show paging", &format!("Paging: {original}"));
    (spec, console)
}

/// `paging.check` and `paging.restore`: paging found on is turned off, and
/// put back as it was found when the session closes.
#[tokio::test]
async fn paging_check_turns_paging_off_and_restore_puts_it_back() {
    let (spec, console) = checked_paging("enable");
    let t = console.typed();
    let mut l = live(spec, console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["terminal length 0", "show paging", "config paging disable"]);
    l.close().await;
    assert_eq!(said(&t), ["terminal length 0", "show paging", "config paging disable", "config paging enable", "logout"]);
}

/// Paging already as wanted: nothing turned off, nothing restored.
#[tokio::test]
async fn paging_already_off_is_left_alone() {
    let (spec, console) = checked_paging("disable");
    let t = console.typed();
    let mut l = live(spec, console);
    l.prepare().await.unwrap();
    l.close().await;
    assert_eq!(said(&t), ["terminal length 0", "show paging", "logout"]);
}

/// `paging.check.in_global`: on a device with contexts, the check and the
/// restore are made in the global context and left again.
#[tokio::test]
async fn paging_check_in_global_runs_in_the_global_context() {
    let spec = json!({
        "prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]",
        "on_open": ["terminal length 0"],
        "contexts": {"kind": "vdom", "detect": {"cmd": "get system status", "match": "^Virtual domain configuration: multiple"}, "enter_global": ["config global"], "leave": ["end"]},
        "paging": {"check": {"cmd": "show paging", "match": r"^Paging: (\w+)", "want": "disable", "in_global": true}, "off": ["config paging disable"], "restore": ["config paging {original}"]},
    });
    let console = Console::new("FGT # ").reply("get system status", "Virtual domain configuration: multiple").reply("show paging", "Paging: enable");
    let t = console.typed();
    let mut l = live(spec, console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["terminal length 0", "get system status", "config global", "show paging", "config paging disable", "end"]);
    l.close().await;
    assert_eq!(&said(&t)[6..], ["config global", "config paging enable", "end"]);
}

/// `paging.answer_more`: each pager marker is answered with a space and
/// the reply reads as if it never paged.
#[tokio::test]
async fn answer_more_reads_past_every_page() {
    let mut console = Console::new("FGT # ").reply("get system status", "one\ntwo\nthree\nfour\nfive");
    console.page_lines = Some(2);
    let t = console.typed();
    let mut l = live(json!({"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]", "paging": {"answer_more": true}}), console);
    let (out, _) = l.send(&allowed("get system status"), Duration::from_secs(5), &[]).await.unwrap();
    assert_eq!(out, "one\ntwo\nthree\nfour\nfive");
    assert_eq!(said(&t), ["get system status"], "the pager's key is no line");
}

// ---------------------------------------------------- failed_when_contains

/// `failed_when_contains`: a reply holding one is the device refusing the
/// command; any other is a reply.
#[tokio::test]
async fn failed_when_contains_marks_a_refusal() {
    let console = Console::new("SW1#").reply("show ip ospf neighbor", "% Invalid input detected at '^' marker.").reply("show clock", "12:00:00.000 UTC Mon Jan 1 2024");
    let mut l = live(ios(), console);
    let failed_when = l.failed_when();
    assert_eq!(failed_when, ["% Invalid input detected", "% Incomplete command"]);
    let (_, failed) = l.send(&allowed("show ip ospf neighbor"), Duration::from_secs(5), &failed_when).await.unwrap();
    assert!(failed);
    let (out, failed) = l.send(&allowed("show clock"), Duration::from_secs(5), &failed_when).await.unwrap();
    assert!(!failed, "{out}");
}

// ----------------------------------------------------------------- on_close

/// `on_close` as a list: its steps typed when the session closes.
#[tokio::test]
async fn on_close_steps_are_typed_at_close() {
    let mut console = ios_console();
    console.prompt = "SW1#".into();
    let t = console.typed();
    let l = live(ios(), console);
    l.close().await;
    assert_eq!(said(&t), ["exit"]);
}

fn confirming() -> Value {
    json!({"prompt_pattern": r"^\S+# ?$", "on_close": {"steps": ["logout"], "confirm": {"prompt": "Do you want", "answer": "y"}}})
}

/// `on_close.confirm`: the device's question answered with its answer.
#[tokio::test]
async fn on_close_confirm_answers_the_question() {
    let mut console = Console::new("SW1# ");
    console.logout_question = Some("Do you want to log out (y/n)? ".into());
    let t = console.typed();
    live(confirming(), console).close().await;
    assert_eq!(said(&t), ["logout", "y"]);
}

/// The catalog's own `session:` block for `os`.
fn catalog_session(os: &str) -> Value {
    let path = format!("{}/../../resources/catalog/{os}.yaml", env!("CARGO_MANIFEST_DIR"));
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    serde_json::to_value(&doc["session"]).unwrap()
}

/// A ProCurve switch with unsaved changes asks whether to save them before
/// it asks whether to log out: closing says no to the first and yes to the
/// second, so the device's configuration is never written.
#[tokio::test]
async fn closing_a_procurve_with_unsaved_changes_does_not_save_them() {
    let mut console = Console::new("SW1# ");
    console.save_question = Some("Do you want to save current configuration [y/n/^C]? ".into());
    console.logout_question = Some("Do you want to log out [y/n]? ".into());
    let t = console.typed();
    let saved = Arc::clone(&console.saved);
    live(catalog_session("aoss"), console).close().await;
    assert!(!*saved.lock().unwrap(), "closing saved the configuration: {:?}", said(&t));
    assert_eq!(said(&t), ["logout", "n", "y"]);
}

/// The same switch with nothing unsaved asks only whether to log out.
#[tokio::test]
async fn closing_a_procurve_answers_its_log_out_question() {
    let mut console = Console::new("SW1# ");
    console.logout_question = Some("Do you want to log out [y/n]? ".into());
    let t = console.typed();
    live(catalog_session("aoss"), console).close().await;
    assert_eq!(said(&t), ["logout", "y"]);
}

/// No question asked: no answer typed.
#[tokio::test]
async fn on_close_confirm_types_nothing_when_nothing_is_asked() {
    let console = Console::new("SW1# ");
    let t = console.typed();
    live(confirming(), console).close().await;
    assert_eq!(said(&t), ["logout"]);
}

/// A confirm answer outside the vocabulary is never typed.
#[tokio::test]
async fn an_on_close_answer_outside_the_vocabulary_is_not_typed() {
    let mut spec = confirming();
    spec["on_close"]["confirm"]["answer"] = json!("write memory");
    let mut console = Console::new("SW1# ");
    console.logout_question = Some("Do you want to log out (y/n)? ".into());
    let t = console.typed();
    live(spec, console).close().await;
    assert!(!typed(&t).iter().any(|l| l.contains("write")), "{:?}", typed(&t));
}

// ----------------------------------------------------------------- contexts

fn asa() -> Value {
    let mut spec = ios();
    spec["contexts"] = json!({
        "kind": "context",
        "detect": {"cmd": "show mode", "match": "^Security context mode: multiple"},
        "list": {"cmd": "show context", "match": r"^[* ](\S+) +\S+"},
        "enter": ["changeto context {ctx}"],
        "leave": ["changeto system"],
        "reprompt": true
    });
    spec["on_open"] = json!(["terminal pager 0"]);
    spec
}

fn asa_console() -> Console {
    let mut c = Console::new("ASA#")
        .reply("show mode", "Security context mode: multiple")
        .reply("show context", "Context Name      Class      Interfaces           Mode         URL\n*admin            default    Management0/0        Routed       disk0:/admin.cfg\n CUST-A           default    Gi0/1                Routed       disk0:/cust-a.cfg");
    c.enabled_prompt = "ASA#".into();
    c.prompts.insert("changeto context CUST-A".into(), "ASA/CUST-A#".into());
    c.prompts.insert("changeto system".into(), "ASA#".into());
    c
}

/// `contexts.detect`, `list` and `kind`: found once logged in.
#[tokio::test]
async fn contexts_are_detected_and_listed_once_logged_in() {
    let console = asa_console();
    let t = console.typed();
    let mut l = live(asa(), console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["terminal pager 0", "show mode", "show context"]);
    assert!(l.has_contexts);
    assert_eq!(l.contexts, ["CUST-A", "admin"]);
    assert_eq!(l.context_kind.as_deref(), Some("context"));
}

/// `contexts.enter` (with its name filled), `leave` and `reprompt`; a name
/// the device did not list is refused with nothing typed.
#[tokio::test]
async fn contexts_enter_and_leave_with_the_catalog_s_steps() {
    let console = asa_console();
    let t = console.typed();
    let mut l = live(asa(), console);
    l.prepare().await.unwrap();
    let before = said(&t).len();
    assert_eq!(l.switch(Some("CUST-A")).await.unwrap().as_deref(), Some("CUST-A"));
    assert_eq!(l.get_prompt().await.unwrap(), "ASA/CUST-A#");
    assert_eq!(l.switch(None).await.unwrap(), None);
    assert_eq!(l.get_prompt().await.unwrap(), "ASA#");
    assert_eq!(&said(&t)[before..], ["changeto context CUST-A", "changeto system"]);
    let e = l.switch(Some("CUST-B")).await.unwrap_err();
    assert_eq!(e.status(), "unsupported");
    assert!(!typed(&t).iter().any(|l| l.contains("CUST-B")));
}

/// `contexts.enter_global`: the global context, left with `leave`.
#[tokio::test]
async fn contexts_enter_global_and_leave_it() {
    let spec = json!({
        "prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]",
        "contexts": {"kind": "vdom", "enter_global": ["config global"], "enter": ["config vdom", "edit {vdom}"], "leave": ["end"]},
    });
    let console = Console::new("FGT # ");
    let t = console.typed();
    let mut l = live(spec, console);
    assert_eq!(l.switch(Some("global")).await.unwrap().as_deref(), Some("global"));
    assert_eq!(l.switch(Some("root")).await.unwrap().as_deref(), Some("root"));
    assert_eq!(said(&t), ["config global", "end", "config vdom", "edit root"]);
}

/// A catalog with no `contexts`: a switch is unsupported.
#[tokio::test]
async fn a_switch_without_contexts_is_unsupported() {
    let mut l = live(ios(), Console::new("SW1#"));
    assert_eq!(l.switch(Some("x")).await.unwrap_err().status(), "unsupported");
}

/// A context probe the allowlist refuses is never typed.
#[tokio::test]
async fn a_context_probe_the_allowlist_refuses_is_not_typed() {
    let mut spec = asa();
    spec["contexts"]["detect"]["cmd"] = json!("reload");
    let mut console = asa_console();
    console.prompt = "ASA#".into();
    let t = console.typed();
    let mut l = live(spec, console);
    let e = l.prepare().await.unwrap_err();
    assert_eq!(e.status(), "refused");
    assert!(!typed(&t).iter().any(|l| l.contains("reload")));
}

// --------------------------------------------------------- what is not carried

/// Telnet, a hop and a login by key are answered `unsupported` before
/// anything is contacted.
#[tokio::test]
async fn what_the_rust_engine_does_not_carry_yet_is_unsupported() {
    let mut s = RustSession::new(Arc::new(Engine::new("/nonexistent")));
    let auth = Auth { username: "u".into(), password: "FIXTURE-password".into(), enable: None, private_key: None };
    let telnet = s.open_session("a", "192.0.2.1", 23, "cisco_ios", &auth, &ios(), 1000, 1000, None, "telnet", &[]).await;
    assert_eq!(telnet.status, "unsupported");
    let keyed = Auth { private_key: Some("/nonexistent/key".into()), ..auth.clone() };
    assert_eq!(s.open_session("b", "192.0.2.1", 22, "cisco_ios", &keyed, &ios(), 1000, 1000, None, "ssh", &[]).await.status, "unsupported");
    assert!(s.sessions.is_empty());
}
