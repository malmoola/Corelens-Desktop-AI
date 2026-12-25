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
const PASSWORD: &str = "FIXTURE-login-password";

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
    /// A wrong secret is answered with the question again, as IOS and the
    /// ASA answer one, rather than with a refusal and the prompt.
    asks_again: bool,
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
    /// A login drawn in the shell: the user name and password it takes,
    /// and which of the two it is asking for (`Some(0)`, `Some(1)`).
    shell_login: Option<(String, String)>,
    login_stage: Option<u8>,
    /// A banner's question waiting for `a` (any other key ends the session).
    awaiting_banner: bool,
    pending_user: bool,
    /// RouterOS: the line typed drawn again after its line end, and the
    /// prompt drawn again after a carriage return.
    echo_twice: bool,
    /// A line that is echoed and never answered: no reply, no prompt.
    silent: Option<String>,
    typed: Arc<Mutex<Vec<String>>>,
    /// Every byte written to the console, as written.
    raw_in: Arc<Mutex<Vec<u8>>>,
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
            asks_again: false,
            page_lines: None,
            pages: VecDeque::new(),
            logout_question: None,
            awaiting_confirm: false,
            save_question: None,
            awaiting_save: false,
            saved: Arc::default(),
            shell_login: None,
            login_stage: None,
            awaiting_banner: false,
            pending_user: false,
            echo_twice: false,
            silent: None,
            typed: Arc::default(),
            raw_in: Arc::default(),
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

    fn raw_in(&self) -> Arc<Mutex<Vec<u8>>> {
        Arc::clone(&self.raw_in)
    }

    /// What the console prints before anything is typed.
    fn greeting(mut self, text: &str) -> Console {
        self.emit(text);
        self
    }

    /// The prompt as it closes a reply.
    fn final_prompt(&self) -> String {
        if self.echo_twice {
            format!("{0}\r{0}", self.prompt)
        } else {
            self.prompt.clone()
        }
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
                let text = if body.is_empty() {
                    String::new()
                } else {
                    lines.join("\r\n") + "\r\n"
                };
                let prompt = self.final_prompt();
                self.emit(&format!("{text}{prompt}"));
            }
        }
    }

    fn line(&mut self, line: &str) {
        let line = line.strip_suffix('\r').unwrap_or(line);
        self.typed.lock().unwrap().push(line.to_string());
        if let (Some(stage), Some((user, password))) = (self.login_stage, self.shell_login.clone())
        {
            self.emit("\r\n");
            match stage {
                0 => {
                    self.typed.lock().unwrap().pop();
                    self.typed.lock().unwrap().push(format!("user:{line}"));
                    self.login_stage = Some(1);
                    self.pending_user = line == user;
                    self.emit("Password:");
                }
                _ if self.pending_user && line == password => {
                    self.login_stage = None;
                    let p = self.prompt.clone();
                    self.emit(&p);
                }
                _ => {
                    self.login_stage = Some(0);
                    self.emit("User: ");
                }
            }
            return;
        }
        if self.awaiting_secret {
            if Some(line) == self.enable_secret.as_deref() {
                self.awaiting_secret = false;
                self.prompt = self.enabled_prompt.clone();
                let p = self.prompt.clone();
                self.emit(&format!("\r\n{p}"));
            } else if self.asks_again {
                self.emit("\r\nPassword: ");
            } else {
                self.awaiting_secret = false;
                let p = self.prompt.clone();
                self.emit(&format!("\r\n% Access denied\r\n\r\n{p}"));
            }
            return;
        }
        self.emit("\r\n");
        if self.echo_twice {
            let again = format!("{}{line}\r\n", self.prompt);
            self.emit(&again);
        }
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
        if self.silent.as_deref() == Some(command) {
            return;
        }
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
        self.raw_in.lock().unwrap().extend_from_slice(bytes);
        for b in bytes {
            if self.awaiting_banner {
                self.awaiting_banner = false;
                self.typed
                    .lock()
                    .unwrap()
                    .push(format!("key:{}", char::from(*b)));
                if *b == b'a' {
                    let p = self.prompt.clone();
                    self.emit(&format!("a\r\n{p}"));
                } else {
                    self.closed = true;
                }
                continue;
            }
            if *b == b' '
                && self.pending.is_empty()
                && (!self.pages.is_empty()
                    || self.out.back().is_some_and(|o| o.ends_with(b" --More-- ")))
            {
                // The pager's key: the marker wiped, the next page drawn.
                let wipe = format!(
                    "{}{}{}",
                    "\x08".repeat(10),
                    " ".repeat(10),
                    "\x08".repeat(10)
                );
                match self.pages.pop_front() {
                    Some(page) if !self.pages.is_empty() => {
                        self.emit(&format!("{wipe}{page} --More-- "))
                    }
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
            if !self.awaiting_secret && self.login_stage != Some(1) {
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
    live_on(spec, console)
}

/// A session over any link, made as `live` makes one over a console.
fn live_on<L: Link>(spec: Value, console: L) -> Live<L> {
    let patterns = Arc::new(Patterns::default());
    let prompt = patterns.get("mi", &prompt_pattern(&spec)).unwrap();
    let answers_more = spec
        .pointer("/paging/answer_more")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let prompt_text = prompt_pattern(&spec);
    let line_end = line_end(&spec);
    let echo_twice = spec.get("prompt_echo_twice").is_some_and(|v| !v.is_null());
    let counts_commands = spec
        .get("prompt_counts_commands")
        .is_some_and(|v| !v.is_null());
    Live {
        host: "192.0.2.10".into(),
        os: "test".into(),
        device: console,
        spec,
        patterns,
        prompt_text,
        prompt,
        answers_more,
        secret: Hidden::new(SECRET),
        enable_given: true,
        user: "sim".into(),
        password: Hidden::new(PASSWORD),
        line_end,
        echo_twice,
        counts_commands,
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
        prompt_read_at_login: false,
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
    let console = Console::new("FGT-1 # ").reply(
        "get system status",
        "Version: FortiGate-100F v7.4.3\nHostname: FGT-1",
    );
    let mut l = live(
        json!({"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]"}),
        console,
    );
    let (out, failed) = l
        .send(&allowed("get system status"), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(out, "Version: FortiGate-100F v7.4.3\nHostname: FGT-1");
    assert!(!failed);
}

/// The AOS-S catalog's prompt is the switch's whole name and its `#` or
/// `>`, not the last character alone, so it is one of the catalog's
/// privilege levels and a reply loses no `#` or `>` of its own.
#[tokio::test]
async fn the_aoss_prompt_is_read_whole() {
    let console = Console::new("SW-ACC-1# ").reply(
        "show trunks",
        "  Port   | Name   Type  | Group Type\n  49     | uplink 10GbE | Trk1  LACP",
    );
    let mut l = live(catalog_session("aoss"), console);
    assert_eq!(l.get_prompt().await.unwrap(), "SW-ACC-1#");
    l.acquire_privilege().await.unwrap();
    let (out, failed) = l
        .send(&allowed("show trunks"), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(
        out,
        "  Port   | Name   Type  | Group Type\n  49     | uplink 10GbE | Trk1  LACP"
    );
    assert!(!failed);
}

/// No prompt in the time given is a timeout, not a reply.
#[tokio::test]
async fn a_prompt_that_never_comes_is_a_timeout() {
    let console = Console::new("odd-prompt> ").reply("show version", "x");
    let mut l = live(json!({"prompt_pattern": r"^never$"}), console);
    let e = l
        .send(&allowed("show version"), Duration::from_secs(1), &[])
        .await
        .unwrap_err();
    assert_eq!(e.status(), "timeout");
}

/// A connection that has stopped taking anything: a write never
/// completes and the close is never answered, as on a link that went
/// half-dead. Neither may hold the session past its deadlines.
struct Wedged;

impl Link for Wedged {
    async fn send_bytes(&mut self, _bytes: &[u8]) -> Result<(), String> {
        std::future::pending().await
    }

    async fn next_bytes(&mut self, wait: Duration) -> Received {
        tokio::time::sleep(wait).await;
        Received::Quiet
    }

    async fn close(self) {
        std::future::pending().await
    }
}

/// A command written to a device that takes nothing is a timeout in the
/// command's own time, not a wait for the operating system to give the
/// connection up.
#[tokio::test(start_paused = true)]
async fn a_device_that_takes_nothing_written_times_out_and_does_not_hang() {
    let mut l = live_on(json!({}), Wedged);
    let started = tokio::time::Instant::now();
    let sent = tokio::time::timeout(
        Duration::from_secs(600),
        l.send(
            &allowed("show ip ospf interface brief"),
            Duration::from_secs(60),
            &[],
        ),
    )
    .await
    .expect("the command waited past ten minutes");
    let stall = stall_of(sent.unwrap_err());
    assert_eq!(stall.phase, "write", "{stall:?}");
    assert!(
        started.elapsed() <= Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
}

/// Closing a session to a device that no longer answers ends in a bounded
/// time: the run goes on to its next device.
#[tokio::test(start_paused = true)]
async fn closing_a_device_that_never_answers_the_close_returns() {
    let started = tokio::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(600), live_on(json!({}), Wedged).close())
        .await
        .expect("the close waited past ten minutes");
    assert!(
        started.elapsed() <= Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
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

/// A line about the password that has ended is not the question. A
/// device that says when the password runs out, to an account its
/// `enable` asks nothing of, sends that line in a packet of its own and
/// its prompt after it: taken for the question, it had the secret typed at
/// the prompt that followed, as a command. Nothing is typed, and the level
/// is the one the prompt shows.
#[tokio::test]
async fn the_secret_is_not_typed_after_a_line_about_the_password_that_has_ended() {
    let mut spec = ios();
    spec["privilege_levels"]["privilege_exec"]["escalate_prompt"] = json!("(?i)password");
    let link = Replay::new(&[
        &[b"\r\nSW1>"],
        &[b"enable"],
        &[b"\r\nThe enable password expires in 3 days\r\n", b"SW1#"],
        &[b"\r\nSW1#"],
    ]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(spec, link);
    l.acquire_privilege().await.unwrap();
    let written = written.lock().unwrap();
    assert!(
        !written.iter().any(|w| w
            .windows(SECRET.len())
            .any(|part| part == SECRET.as_bytes())),
        "the secret was typed where nothing asked for it"
    );
    assert_eq!(
        *written,
        [&b"\n"[..], &b"enable"[..], &b"\n"[..], &b"\n"[..]],
        "a line end, the escalation, its line end, a line end for the prompt"
    );
    assert_eq!(l.seen_prompt.as_deref(), Some("SW1#"));
}

/// The question on the line still open is answered as before with a
/// notice about the password above it, and one that is itself a prompt
/// (a device named for what the question's pattern matches) is not.
#[tokio::test]
async fn the_secret_is_typed_at_the_open_question_and_never_at_a_prompt_that_reads_like_one() {
    let mut spec = ios();
    spec["privilege_levels"]["privilege_exec"]["escalate_prompt"] = json!("(?i)password");
    let link = Replay::new(&[
        &[b"\r\nSW1>"],
        &[b"enable"],
        &[
            b"\r\nThe enable password expires in 3 days\r\n",
            b"Password: ",
        ],
        &[],
        &[b"\r\nSW1#"],
        &[b"\r\nSW1#"],
    ]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(spec.clone(), link);
    l.acquire_privilege().await.unwrap();
    let secrets = written
        .lock()
        .unwrap()
        .iter()
        .filter(|w| w.as_slice() == SECRET.as_bytes())
        .count();
    assert_eq!(secrets, 1);

    let link = Replay::new(&[
        &[b"\r\npassword-lab>"],
        &[b"enable"],
        &[b"\r\npassword-lab#"],
        &[b"\r\npassword-lab#"],
    ]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(spec, link);
    l.acquire_privilege().await.unwrap();
    assert!(
        !written
            .lock()
            .unwrap()
            .iter()
            .any(|w| w.as_slice() == SECRET.as_bytes()),
        "the secret was typed at a prompt"
    );
}

/// A notice about the password that the end of a packet cut before its
/// line end reads as the line still open. It is not the question: the
/// rest of it follows, and the prompt, and nothing is typed. A question
/// ends in a colon; a line the question's pattern matches that does not
/// is the question only once nothing has followed it for a moment, and is
/// answered then.
#[tokio::test(start_paused = true)]
async fn a_line_about_the_password_still_being_drawn_is_not_given_the_secret() {
    let mut spec = ios();
    spec["privilege_levels"]["privilege_exec"]["escalate_prompt"] = json!("(?i)password");
    let link = Timed::new(vec![
        vec![(0, b"\r\nSW1>".to_vec())],
        vec![(0, b"enable".to_vec())],
        vec![
            (0, b"\r\nThe enable password expires".to_vec()),
            (200, b" in 3 days\r\nSW1#".to_vec()),
        ],
        vec![(0, b"\r\nSW1#".to_vec())],
    ]);
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(spec.clone(), link);
    l.acquire_privilege().await.unwrap();
    {
        let writes = writes.lock().unwrap();
        assert!(
            !writes
                .iter()
                .any(|(_, w)| w.as_slice() == SECRET.as_bytes()),
            "the secret was typed at a notice"
        );
        assert_eq!(writes.len(), 4);
    }

    let link = Timed::new(vec![
        vec![(0, b"\r\nSW1>".to_vec())],
        vec![(0, b"enable".to_vec())],
        vec![(0, b"\r\nEnter the enable password".to_vec())],
        vec![],
        vec![(0, b"\r\nSW1#".to_vec())],
        vec![(0, b"\r\nSW1#".to_vec())],
    ]);
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(spec, link);
    l.acquire_privilege().await.unwrap();
    let writes = writes.lock().unwrap();
    let secrets: Vec<&Stamped> = writes
        .iter()
        .filter(|(_, w)| w.as_slice() == SECRET.as_bytes())
        .collect();
    assert_eq!(secrets.len(), 1);
    // After the line end that followed `enable`, the third write.
    let waited = secrets[0].0 - writes[2].0;
    assert!(
        waited >= PROMPT_SETTLE && waited < PROMPT_SETTLE + Duration::from_millis(100),
        "{waited:?}"
    );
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

/// A device that answers a wrong secret by asking for it again (IOS and
/// the ASA ask three times before they say it was wrong) has refused it:
/// the answer is `auth`, and the secret was typed once. Waited out, the
/// second question was a timeout, which a run tries again, and every try
/// typed the same wrong secret at the device.
#[tokio::test]
async fn a_secret_asked_for_again_is_refused_and_is_not_typed_a_second_time() {
    let mut console = ios_console();
    console.enable_secret = Some("FIXTURE-another-secret".into());
    console.asks_again = true;
    let t = console.typed();
    let mut l = live(ios(), console);
    let e = l.acquire_privilege().await.unwrap_err();
    assert_eq!(e.status(), "auth", "{}", e.message());
    assert!(
        e.message().contains("did not accept the secret"),
        "{}",
        e.message()
    );
    assert_eq!(said(&t), ["enable", SECRET]);
    assert!(!e.message().contains(SECRET) && !format!("{e:?}").contains(SECRET));
}

/// A question still on the screen when the secret is typed (a device that
/// draws it again) is not a refusal: the prompt that follows it is the
/// answer, and the secret was typed once.
#[tokio::test]
async fn a_question_drawn_again_before_the_prompt_is_not_a_refusal() {
    let mut spec = ios();
    spec["privilege_levels"]["privilege_exec"]
        .as_object_mut()
        .unwrap()
        .remove("escalate_prompt");
    let link = Replay::new(&[
        &[b"\r\nSW1>"],
        &[b"enable"],
        &[b"\r\nPassword: "],
        &[b"\rPassword: "],
        &[b"\r\nSW1#"],
        &[b"\r\nSW1#"],
    ]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(spec, link);
    l.acquire_privilege().await.unwrap();
    let secrets = written
        .lock()
        .unwrap()
        .iter()
        .filter(|w| w.as_slice() == SECRET.as_bytes())
        .count();
    assert_eq!(secrets, 1);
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
    assert_eq!(
        said(&t),
        ["enable", SECRET, "terminal length 0", "terminal width 512"]
    );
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

/// A step that holds its own line ends (VRP's `screen-width 256\ny\n\n`,
/// which some versions answer with a question and some do not) is written
/// as it is, as scrapli_community's VRP driver writes it, and the session
/// finds its prompt again before the next command: no echo of the whole
/// step is waited for, and the next reply is the next command's alone.
#[tokio::test]
async fn an_on_open_step_with_its_own_line_ends_is_written_as_it_is() {
    let spec = json!({
        "privilege_levels": {"privilege_exec": {"pattern": r"^<[a-z0-9.\-_@()/:]{1,48}>\s*$"}},
        "default_privilege": "privilege_exec",
        "on_open": ["screen-length 0 temporary", "screen-width 256\ny\n\n"],
    });
    let console = Console::new("<HW-1>")
        .reply("screen-length 0 temporary", "Info: The configuration takes effect on the current user terminal interface only.")
        .reply("screen-width 256", "Warning: This operation will change the screen width of the terminal. Continue? [Y/N]:")
        .reply("display version", "Huawei Versatile Routing Platform Software");
    let t = console.typed();
    let raw = console.raw_in();
    let mut l = live(spec, console);
    l.prepare().await.unwrap();
    let whole = b"screen-width 256\ny\n\n";
    assert!(
        raw.lock().unwrap().windows(whole.len()).any(|w| w == whole),
        "written as one"
    );
    assert_eq!(
        said(&t),
        ["screen-length 0 temporary", "screen-width 256", "y"]
    );
    let (out, _) = l
        .send(&allowed("display version"), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(out, "Huawei Versatile Routing Platform Software");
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

/// Before it types anything the pass ends a line and waits for the
/// prompt, as scrapli's generic driver does when it opens: a switch still
/// holding a notice on "Press any key to continue" takes that line end as
/// its key, not the `t` of `terminal length 0`.
#[tokio::test]
async fn the_generic_pass_waits_for_a_prompt_before_it_types() {
    let console = Console::new("SW1# ");
    let t = console.typed();
    let mut l = live(json!({}), console);
    l.os = "generic".into();
    l.prepare().await.unwrap();
    assert_eq!(typed(&t), ["", "terminal length 0"]);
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
    assert_eq!(
        said(&t),
        ["terminal length 0", "show paging", "config paging disable"]
    );
    l.close().await;
    assert_eq!(
        said(&t),
        [
            "terminal length 0",
            "show paging",
            "config paging disable",
            "config paging enable",
            "logout"
        ]
    );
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
    let console = Console::new("FGT # ")
        .reply(
            "get system status",
            "Virtual domain configuration: multiple",
        )
        .reply("show paging", "Paging: enable");
    let t = console.typed();
    let mut l = live(spec, console);
    l.prepare().await.unwrap();
    assert_eq!(
        said(&t),
        [
            "terminal length 0",
            "get system status",
            "config global",
            "show paging",
            "config paging disable",
            "end"
        ]
    );
    l.close().await;
    assert_eq!(
        &said(&t)[6..],
        ["config global", "config paging enable", "end"]
    );
}

/// `paging.answer_more`: each pager marker is answered with a space and
/// the reply reads as if it never paged.
#[tokio::test]
async fn answer_more_reads_past_every_page() {
    let mut console =
        Console::new("FGT # ").reply("get system status", "one\ntwo\nthree\nfour\nfive");
    console.page_lines = Some(2);
    let t = console.typed();
    let mut l = live(
        json!({"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]", "paging": {"answer_more": true}}),
        console,
    );
    let (out, _) = l
        .send(&allowed("get system status"), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(out, "one\ntwo\nthree\nfour\nfive");
    assert_eq!(
        said(&t),
        ["get system status"],
        "the pager's key is no line"
    );
}

/// A device that pages although its catalog turns paging off (its
/// `terminal length 0` refused, say) has each marker answered and its
/// reply read whole, with no marker left in it, rather than waited on
/// until the command's deadline closes the session.
#[tokio::test]
async fn a_reply_that_pages_where_paging_was_turned_off_is_read_whole() {
    let mut console = Console::new("SW1#").reply(
        "show interfaces status",
        "Port  Status\nGi1/0/1  up\nGi1/0/2  up\nGi1/0/3  down\nGi1/0/4  up\nGi1/0/5  up",
    );
    console.page_lines = Some(2);
    let t = console.typed();
    let raw = console.raw_in();
    let mut l = live(ios(), console);
    let (out, failed) = l
        .send(
            &allowed("show interfaces status"),
            Duration::from_secs(5),
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        out,
        "Port  Status\nGi1/0/1  up\nGi1/0/2  up\nGi1/0/3  down\nGi1/0/4  up\nGi1/0/5  up"
    );
    assert!(!failed);
    assert_eq!(said(&t), ["show interfaces status"], "the key is no line");
    let spaces = raw.lock().unwrap().iter().filter(|b| **b == b' ').count();
    assert_eq!(spaces, 2 + 2, "two in the command, one per marker");
}

/// Paging that stayed on is noted, and a reply that does not page is not.
#[tokio::test]
async fn paging_that_stayed_on_is_noted() {
    let mut console = Console::new("SW1#")
        .reply("show clock", "12:00:00.000 UTC Mon Jan 1 2024")
        .reply("show interfaces status", "a\nb\nc");
    console.page_lines = Some(2);
    let mut l = live(ios(), console);
    l.send(&allowed("show clock"), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert!(!l.paged_unasked);
    l.send(
        &allowed("show interfaces status"),
        Duration::from_secs(5),
        &[],
    )
    .await
    .unwrap();
    assert!(l.paged_unasked);
}

/// A marker inside a reply's text, with more text after it, is not a
/// pager, even where a packet ends just after it: no key is pressed, and
/// the reply ends at its prompt.
#[tokio::test]
async fn a_marker_in_the_middle_of_a_reply_is_text() {
    let cmd = "show interfaces description";
    let link = Replay::new(&[
        &[cmd.as_bytes()],
        &[
            b"\r\nGi1/0/1  up  up  uplink --More-- spare\r\n",
            b"Gi1/0/2  up  up  access\r\nSW1#",
        ],
    ]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(ios(), link);
    let (out, _) = l
        .send(&allowed(cmd), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(
        out,
        "Gi1/0/1  up  up  uplink --More-- spare\nGi1/0/2  up  up  access"
    );
    assert!(!l.paged_unasked);
    assert_eq!(
        *written.lock().unwrap(),
        [cmd.as_bytes().to_vec(), b"\n".to_vec()],
        "no pager's key"
    );
}

/// A marker at the end of a line of the reply, a packet ending just after
/// that line, is text too: a pager waits on the marker's own line, so no
/// key is pressed and the line is kept as the device sent it.
#[tokio::test]
async fn a_marker_ending_a_line_of_the_reply_is_text() {
    let cmd = "show interfaces description";
    let link = Replay::new(&[
        &[cmd.as_bytes()],
        &[
            b"\r\nGi1/0/1  up  up  spare --More--\r\n",
            b"Gi1/0/2  up  up  access\r\nSW1#",
        ],
    ]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(ios(), link);
    let (out, _) = l
        .send(&allowed(cmd), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(
        out,
        "Gi1/0/1  up  up  spare --More--\nGi1/0/2  up  up  access"
    );
    assert!(!l.paged_unasked);
    assert_eq!(
        *written.lock().unwrap(),
        [cmd.as_bytes().to_vec(), b"\n".to_vec()],
        "no pager's key"
    );
}

/// An opening step the device refuses (command authorization) is noted
/// with the device's words, and the session goes on to the next step.
#[tokio::test]
async fn an_opening_step_the_device_refuses_is_noted_and_the_session_goes_on() {
    let console = ios_console().reply("terminal length 0", "Command authorization failed.");
    let t = console.typed();
    let mut l = live(ios(), console);
    l.prepare().await.unwrap();
    assert_eq!(
        l.refused_steps,
        [(
            "terminal length 0".to_string(),
            "Command authorization failed.".to_string()
        )]
    );
    assert_eq!(
        said(&t),
        ["enable", SECRET, "terminal length 0", "terminal width 512"]
    );
    // The catalog's own refusals count too.
    let console = ios_console().reply(
        "terminal width 512",
        "                 ^\n% Invalid input detected at '^' marker.",
    );
    let mut l = live(ios(), console);
    l.prepare().await.unwrap();
    assert_eq!(
        l.refused_steps,
        [(
            "terminal width 512".to_string(),
            "% Invalid input detected at '^' marker.".to_string()
        )]
    );
}

// -------------------------------------------------- a stream cut anywhere

/// A device that answers each write with the chunks scripted for it, in
/// order, and nothing once the script runs out: a reply cut at exact
/// places, or a device that stops.
struct Replay {
    answers: VecDeque<Vec<Vec<u8>>>,
    out: VecDeque<Vec<u8>>,
    /// Every write, as written.
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Replay {
    fn new(answers: &[&[&[u8]]]) -> Replay {
        Replay {
            answers: answers
                .iter()
                .map(|a| a.iter().map(|c| c.to_vec()).collect())
                .collect(),
            out: VecDeque::new(),
            written: Arc::default(),
        }
    }
}

impl Link for Replay {
    async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.written.lock().unwrap().push(bytes.to_vec());
        if let Some(chunks) = self.answers.pop_front() {
            self.out.extend(chunks);
        }
        Ok(())
    }

    async fn next_bytes(&mut self, _wait: Duration) -> Received {
        self.out
            .pop_front()
            .map(Received::Data)
            .unwrap_or(Received::Quiet)
    }

    async fn close(self) {}
}

/// A prompt drawn with a terminal code that the end of a packet cuts in
/// two is still the prompt, and so is an echo with one cut the same way:
/// read a packet at a time, half a code is left in and neither is found.
#[tokio::test]
async fn a_terminal_code_split_between_packets_hides_neither_prompt_nor_echo() {
    let link = Replay::new(&[
        &[b"show \x1b[1", b"mversion\x1b[0m"],
        &[b"\r\nVersion 1.0\r\nSW1#\x1b[", b"K"],
    ]);
    let mut l = live_on(ios(), link);
    let (out, _) = l
        .send(&allowed("show version"), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(out, "Version 1.0");

    let link = Replay::new(&[&[b"\r\n\x1b[1;32mSW1\x1b[0m#\x1b", b"[K"]]);
    let mut l = live_on(ios(), link);
    assert_eq!(l.get_prompt().await.unwrap(), "SW1#");
}

// ------------------------------------------------------ where a stall was

fn stall_of(t: Trouble) -> Stalled {
    match t {
        Trouble::Timeout(s) => s,
        other => panic!("not a timeout: {other:?}"),
    }
}

/// A device that never echoes the command: the stall is at the echo, and
/// what it sent instead is its end.
#[tokio::test]
async fn a_command_never_echoed_stalls_at_the_echo() {
    let link = Replay::new(&[&[b"\r\n% Session idle\r\n"]]);
    let mut l = live_on(ios(), link);
    let s = stall_of(
        l.send(&allowed("show version"), Duration::from_secs(5), &[])
            .await
            .unwrap_err(),
    );
    assert_eq!(s.phase, "echo");
    let r = l.stall_record(&s);
    assert_eq!(r["phase"], "echo");
    assert_eq!(r["bytes"], 16);
    assert_eq!(r["tail"], "% Session idle");
    assert!(r["quiet_ms"].is_u64(), "{r}");
}

/// A device that echoes the command and then sends nothing, and one that
/// was still sending when time ran out: both stall at the prompt, told
/// apart by what arrived after the line end.
#[tokio::test]
async fn an_echo_and_then_silence_or_a_part_of_the_reply_stalls_at_the_prompt() {
    let cmd = "show ip ospf interface brief";
    let link = Replay::new(&[&[cmd.as_bytes()], &[b"\r\n"]]);
    let mut l = live_on(ios(), link);
    let s = stall_of(
        l.send(&allowed(cmd), Duration::from_secs(5), &[])
            .await
            .unwrap_err(),
    );
    let r = l.stall_record(&s);
    assert_eq!(
        (r["phase"].as_str(), r["bytes"].as_u64()),
        (Some("prompt"), Some(1))
    );
    assert_eq!(r["tail"], "");

    let link = Replay::new(&[
        &[cmd.as_bytes()],
        &[b"\r\nInterface    PID   Area  IP Address/Mask\r\nGi1/0/1      1     0     192.0.2.1/30\r\n"],
    ]);
    let mut l = live_on(ios(), link);
    let s = stall_of(
        l.send(&allowed(cmd), Duration::from_secs(5), &[])
            .await
            .unwrap_err(),
    );
    let r = l.stall_record(&s);
    assert_eq!(r["phase"], "prompt");
    assert!(r["bytes"].as_u64().unwrap() > 60, "{r}");
    assert!(
        r["tail"]
            .as_str()
            .unwrap()
            .ends_with("Gi1/0/1      1     0     192.0.2.1/30"),
        "{r}"
    );
}

/// A reply that stops at a pager's marker and goes no further once the
/// key is pressed stalls at the pager.
#[tokio::test]
async fn a_reply_stopped_at_a_marker_stalls_at_the_pager() {
    let link = Replay::new(&[
        &[b"show interfaces status"],
        &[b"\r\nPort  Status\r\nGi1/0/1  up\r\n --More-- "],
    ]);
    let mut l = live_on(ios(), link);
    let s = stall_of(
        l.send(
            &allowed("show interfaces status"),
            Duration::from_secs(5),
            &[],
        )
        .await
        .unwrap_err(),
    );
    let r = l.stall_record(&s);
    assert_eq!(r["phase"], "pager");
    assert!(r["tail"].as_str().unwrap().ends_with("--More--"), "{r}");
    // The same where the catalog says replies page.
    let link = Replay::new(&[
        &[b"get system status"],
        &[b"\r\nVersion: v7.4.3\r\n--More-- "],
    ]);
    let mut l = live_on(
        json!({"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]", "paging": {"answer_more": true}}),
        link,
    );
    let s = stall_of(
        l.send(&allowed("get system status"), Duration::from_secs(5), &[])
            .await
            .unwrap_err(),
    );
    assert_eq!(s.phase, "pager");
}

/// The end of a stalled reply is kept with every secret masked: the
/// login's password and enable secret wherever they appear, a
/// configuration's secrets, and the value of any line naming one.
#[tokio::test]
async fn the_end_of_a_stalled_reply_is_kept_with_its_secrets_masked() {
    let reply = format!(
        "\r\nhostname SW1\r\nsnmp-server community FAKE-COMMUNITY RO\r\nusername reader secret 5 $1$FAKE$notreal\r\nbanner {PASSWORD} and {SECRET}\r\n"
    );
    let link = Replay::new(&[&[b"show running-config"], &[reply.as_bytes()]]);
    let mut l = live_on(ios(), link);
    let s = stall_of(
        l.send(&allowed("show running-config"), Duration::from_secs(5), &[])
            .await
            .unwrap_err(),
    );
    let tail = l.stall_record(&s)["tail"].as_str().unwrap().to_string();
    assert!(tail.contains("hostname SW1"), "{tail}");
    for secret in [PASSWORD, SECRET, "FAKE-COMMUNITY", "$1$FAKE$notreal"] {
        assert!(!tail.contains(secret), "{secret} in {tail}");
    }
}

/// Only the end is kept: a long reply's tail is its last characters, and
/// a line the kept part starts inside is not kept.
#[tokio::test]
async fn only_the_end_of_a_long_stalled_reply_is_kept() {
    let mut reply = String::from("\r\n");
    for i in 0..400 {
        reply.push_str(&format!("Gi1/0/{i}  up  up\r\n"));
    }
    let link = Replay::new(&[&[b"show interfaces status"], &[reply.as_bytes()]]);
    let mut l = live_on(ios(), link);
    let s = stall_of(
        l.send(
            &allowed("show interfaces status"),
            Duration::from_secs(5),
            &[],
        )
        .await
        .unwrap_err(),
    );
    assert!(s.seen.len() <= STALL_KEEP);
    let r = l.stall_record(&s);
    assert_eq!(r["bytes"].as_u64().unwrap() as usize, reply.len() - 400 - 1);
    let tail = r["tail"].as_str().unwrap();
    assert!(tail.chars().count() <= STALL_TAIL_CHARS, "{tail}");
    assert!(tail.ends_with("Gi1/0/399  up  up"), "{tail}");
}

// ---------------------------------------------------- failed_when_contains

/// `failed_when_contains`: a reply holding one is the device refusing the
/// command; any other is a reply.
#[tokio::test]
async fn failed_when_contains_marks_a_refusal() {
    let console = Console::new("SW1#")
        .reply(
            "show ip ospf neighbor",
            "% Invalid input detected at '^' marker.",
        )
        .reply("show clock", "12:00:00.000 UTC Mon Jan 1 2024");
    let mut l = live(ios(), console);
    let failed_when = l.failed_when();
    assert_eq!(
        failed_when,
        ["% Invalid input detected", "% Incomplete command"]
    );
    let (_, failed) = l
        .send(
            &allowed("show ip ospf neighbor"),
            Duration::from_secs(5),
            &failed_when,
        )
        .await
        .unwrap();
    assert!(failed);
    let (out, failed) = l
        .send(&allowed("show clock"), Duration::from_secs(5), &failed_when)
        .await
        .unwrap();
    assert!(!failed, "{out}");
}

/// A FortiOS or FortiSwitchOS refusal whose first line is not one the
/// catalog lists (`ambiguous command before ...`) is still a refusal: the
/// `Command fail. Return code` line that ends every one of them is listed.
/// The same reply recorded as answered was asked again on every run.
#[tokio::test]
async fn a_fortios_refusal_is_known_by_the_line_that_ends_every_one() {
    for os in ["fortios", "fortiswitch"] {
        let console = Console::new("LAB-FW # ")
            .reply(
                "diagnose sys sdwan service",
                "ambiguous command before 'service'\nCommand fail. Return code -7",
            )
            .reply(
                "show system virtual-wan-link",
                "command parse error before 'virtual-wan-link'\nCommand fail. Return code -61",
            )
            .reply("get system status", "Version: FortiGate-60F v7.4.4");
        let mut l = live(catalog_session(os), console);
        let failed_when = l.failed_when();
        for refused in ["diagnose sys sdwan service", "show system virtual-wan-link"] {
            let (out, failed) = l
                .send(&allowed(refused), Duration::from_secs(5), &failed_when)
                .await
                .unwrap();
            assert!(failed, "{os}: `{refused}` was taken as answered: {out}");
        }
        let (out, failed) = l
            .send(
                &allowed("get system status"),
                Duration::from_secs(5),
                &failed_when,
            )
            .await
            .unwrap();
        assert!(!failed, "{os}: {out}");
    }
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
    let path = format!(
        "{}/../../resources/catalog/{os}.yaml",
        env!("CARGO_MANIFEST_DIR")
    );
    let doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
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
    assert!(
        !*saved.lock().unwrap(),
        "closing saved the configuration: {:?}",
        said(&t)
    );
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
    assert!(
        !typed(&t).iter().any(|l| l.contains("write")),
        "{:?}",
        typed(&t)
    );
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
    c.prompts
        .insert("changeto context CUST-A".into(), "ASA/CUST-A#".into());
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

/// A session that did not open is said by what stopped it. With no prompt
/// ever drawn after the login, that is the missing prompt. Once the prompt
/// has been seen, what runs out of time is a command the preparation sent
/// (the question that finds the contexts, the step into a privilege
/// level, a paging step), and it is said as a command that timed out.
#[tokio::test]
async fn a_preparation_that_stalls_says_whether_a_prompt_or_a_command_did() {
    // Nothing is ever drawn.
    let mut l = live(ios(), Console::new(""));
    let stalled = l.prepare().await.unwrap_err();
    assert_eq!(stalled.status(), "timeout");
    assert_eq!(l.stopped_by(&stalled), Some(crate::failure::NO_PROMPT));

    // The prompt is drawn, and the question that finds the contexts is
    // echoed and never answered.
    let mut console = asa_console();
    console.silent = Some("show mode".into());
    let t = console.typed();
    let mut l = live(asa(), console);
    let stalled = l.prepare().await.unwrap_err();
    assert_eq!(stalled.status(), "timeout");
    assert_eq!(said(&t), ["terminal pager 0", "show mode"]);
    assert_eq!(
        l.stopped_by(&stalled),
        Some(crate::failure::COMMAND_TIMEOUT)
    );

    // The step into the privileged level never draws its question.
    let mut console = ios_console();
    console.silent = Some("enable".into());
    let mut l = live(ios(), console);
    let stalled = l.prepare().await.unwrap_err();
    assert_eq!(stalled.status(), "timeout");
    assert_eq!(
        l.stopped_by(&stalled),
        Some(crate::failure::COMMAND_TIMEOUT)
    );

    // A paging step is echoed and never answered.
    let mut console = Console::new("SW1#");
    console.silent = Some("terminal length 0".into());
    let mut l = live(ios(), console);
    let stalled = l.prepare().await.unwrap_err();
    assert_eq!(
        l.stopped_by(&stalled),
        Some(crate::failure::COMMAND_TIMEOUT)
    );

    // What is no timeout is said by its status alone.
    assert_eq!(l.stopped_by(&Trouble::Auth("refused".into())), None);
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
    assert_eq!(
        l.switch(Some("CUST-A")).await.unwrap().as_deref(),
        Some("CUST-A")
    );
    assert_eq!(l.get_prompt().await.unwrap(), "ASA/CUST-A#");
    assert_eq!(l.switch(None).await.unwrap(), None);
    assert_eq!(l.get_prompt().await.unwrap(), "ASA#");
    assert_eq!(
        &said(&t)[before..],
        ["changeto context CUST-A", "changeto system"]
    );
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
    assert_eq!(
        l.switch(Some("global")).await.unwrap().as_deref(),
        Some("global")
    );
    assert_eq!(
        l.switch(Some("root")).await.unwrap().as_deref(),
        Some("root")
    );
    assert_eq!(
        said(&t),
        ["config global", "end", "config vdom", "edit root"]
    );
}

/// A catalog with no `contexts`: a switch is unsupported.
#[tokio::test]
async fn a_switch_without_contexts_is_unsupported() {
    let mut l = live(ios(), Console::new("SW1#"));
    assert_eq!(
        l.switch(Some("x")).await.unwrap_err().status(),
        "unsupported"
    );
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

// ------------------------------------------- irregular logins and banners
//
// Built from documentation, not from a device: AireOS's login in the shell
// from scrapli_community's cisco_aireos driver (auth bypass) and netmiko's
// cisco_wlc_ssh.py; RouterOS's doubled echo and its console login options
// from scrapli_community's mikrotik_routeros driver and MikroTik's console
// login documentation; Junos's context line from scrapli's JunosDriver
// prompt and netmiko's juniper.py; FortiOS's banner question from
// scrapli_community's FortinetFortiOSDriver and netmiko's fortinet_ssh.py.
// Each console below draws what those describe; none was recorded.

fn aireos_console(password: &str) -> Console {
    let mut c = Console::new("(Cisco Controller) >").greeting("(Cisco Controller)\r\nUser: ");
    c.shell_login = Some(("sim".into(), password.into()));
    c.login_stage = Some(0);
    c
}

/// `login` (AireOS, from documentation): the controller takes any SSH
/// login and asks for the user name and the password again in its shell.
/// Each is typed only once its question is shown, then the session goes on
/// as any other: the prompt, then `config paging disable`.
#[tokio::test]
async fn aireos_logs_in_again_in_its_shell_built_from_documentation() {
    let console = aireos_console(PASSWORD);
    let t = console.typed();
    let mut l = live(catalog_session("cisco_wlc_aireos"), console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["user:sim", PASSWORD, "config paging disable"]);
    assert_eq!(l.get_prompt().await.unwrap(), "(Cisco Controller) >");
}

/// A controller that asks for the user name again after the password
/// refused the login: `auth`, and nothing is tried a second time.
#[tokio::test]
async fn aireos_refusing_the_shell_login_is_auth_and_not_retried_built_from_documentation() {
    let console = aireos_console("FIXTURE-another-password");
    let t = console.typed();
    let mut l = live(catalog_session("cisco_wlc_aireos"), console);
    let e = l.prepare().await.unwrap_err();
    assert_eq!(e.status(), "auth");
    assert_eq!(said(&t), ["user:sim", PASSWORD]);
    assert!(!e.message().contains(PASSWORD) && !format!("{e:?}").contains(PASSWORD));
}

/// A controller that shows its prompt straight away asks for nothing, and
/// nothing of the login is typed.
#[tokio::test]
async fn aireos_showing_its_prompt_gets_no_shell_login_built_from_documentation() {
    let console = Console::new("(Cisco Controller) >").greeting("(Cisco Controller) >");
    let t = console.typed();
    let mut l = live(catalog_session("cisco_wlc_aireos"), console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["config paging disable"]);
}

/// A user name that would end its line and type another is never typed.
#[tokio::test]
async fn a_shell_login_name_of_more_than_one_line_is_refused() {
    let console = aireos_console(PASSWORD);
    let t = console.typed();
    let mut l = live(catalog_session("cisco_wlc_aireos"), console);
    l.user = "sim\nreload".into();
    assert_eq!(l.prepare().await.unwrap_err().status(), "auth");
    assert!(said(&t).is_empty(), "{:?}", typed(&t));
}

/// `prompt_echo_twice` and `return_char` (RouterOS, from documentation):
/// each line ends with a carriage return and a line feed; the device draws
/// the command again after it and redraws its prompt, and the reply is the
/// output alone, as scrapli_community's driver reads it.
#[tokio::test]
async fn routeros_echoes_twice_and_its_reply_is_the_output_alone_built_from_documentation() {
    let mut console = Console::new("[sim@MikroTik] > ").reply("/system resource print", "                   uptime: 1d2h3m\n                  version: 7.12 (stable)\n            board-name: CHR");
    console.echo_twice = true;
    let raw = console.raw_in();
    let mut l = live(catalog_session("mikrotik_routeros"), console);
    let (out, failed) = l
        .send(
            &allowed("/system resource print"),
            Duration::from_secs(5),
            &[],
        )
        .await
        .unwrap();
    assert_eq!(out, "                   uptime: 1d2h3m\n                  version: 7.12 (stable)\n            board-name: CHR");
    assert!(!failed);
    assert_eq!(
        raw.lock().unwrap().as_slice(),
        b"/system resource print\r\n"
    );
}

/// RouterOS's console options ride on the SSH login's user name, as
/// scrapli_community's driver adds them; nothing but `+` and letters and
/// digits may.
#[test]
fn routeros_login_options_ride_on_the_user_name_built_from_documentation() {
    assert_eq!(
        catalog_session("mikrotik_routeros")
            .pointer("/login/username_suffix")
            .and_then(Value::as_str),
        Some("+cet511w4098h")
    );
    assert!(is_login_option("+cet511w4098h"));
    for bad in ["cet", "+", "+c t", "+c\n", "+c;reload"] {
        assert!(!is_login_option(bad), "{bad:?}");
    }
    assert_eq!(line_end(&catalog_session("mikrotik_routeros")), "\r\n");
    assert_eq!(line_end(&catalog_session("cisco_ios")), "\n");
}

/// `strip_context_lines` (Junos, from documentation): on a chassis with
/// more than one routing engine or member, `{master:0}` is drawn on its
/// own line above the prompt. The catalog's prompt takes it in, so it
/// leaves the reply with the prompt, as scrapli's Junos prompt takes it.
#[tokio::test]
async fn junos_context_line_leaves_with_the_prompt_built_from_documentation() {
    let console = Console::new("{master:0}\r\nsim@ACC-J1> ").reply(
        "show version",
        "Hostname: ACC-J1\nModel: ex4300-48p\nJunos: 21.4R3-S5.4",
    );
    let mut l = live(catalog_session("juniper_junos"), console);
    let (out, _) = l
        .send(&allowed("show version"), Duration::from_secs(5), &[])
        .await
        .unwrap();
    assert_eq!(
        out,
        "Hostname: ACC-J1\nModel: ex4300-48p\nJunos: 21.4R3-S5.4"
    );
    assert_eq!(l.get_prompt().await.unwrap(), "{master:0}\nsim@ACC-J1>");
}

/// Every operational-mode line the catalog's `strip_context_lines` names
/// is one the catalog's prompt takes in above the prompt, so none can be
/// left in a reply. (`[edit]` is drawn only in configuration mode, which a
/// reading session never enters.)
#[test]
fn every_junos_context_line_is_part_of_the_prompt() {
    let spec = catalog_session("juniper_junos");
    let strip = fancy_regex::Regex::new(&format!(
        "(?m){}",
        spec.pointer("/strip_context_lines/pattern")
            .and_then(Value::as_str)
            .unwrap()
    ))
    .unwrap();
    let prompt = Patterns::default()
        .get("mi", &prompt_pattern(&spec))
        .unwrap();
    for line in [
        "{master}",
        "{master:0}",
        "{backup:1}",
        "{line}",
        "{primary:0}",
        "{secondary:1}",
    ] {
        assert!(
            strip.is_match(line).unwrap(),
            "{line} is not a context line"
        );
        let shown = format!("{line}\nsim@ACC-J1> ");
        let m = prompt
            .find(&shown)
            .unwrap()
            .unwrap_or_else(|| panic!("{line}: no prompt"));
        assert_eq!(m.start(), 0, "{line} is not taken in with the prompt");
    }
}

/// `banner` (FortiOS, from documentation): the post-login banner's
/// question is answered with `a`, a key and no line, and only once it is
/// shown; the session goes on at the prompt.
#[tokio::test]
async fn fortios_banner_question_is_answered_with_a_built_from_documentation() {
    let mut console = Console::new("FGT-1 # ")
        .greeting("\r\nThis is a simulated FortiGate.\r\n(Press 'a' to accept):");
    console.awaiting_banner = true;
    let t = console.typed();
    let mut l = live(catalog_session("fortios"), console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["key:a", "get system status"]);
    assert_eq!(l.get_prompt().await.unwrap(), "FGT-1 #");
}

/// A FortiGate that shows its prompt without a question gets no `a`,
/// which would be the start of its first command.
#[tokio::test]
async fn no_banner_question_no_answer() {
    let console =
        Console::new("FGT-1 # ").greeting("\r\nThis is a simulated FortiGate.\r\nFGT-1 # ");
    let t = console.typed();
    let mut l = live(catalog_session("fortios"), console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["get system status"]);
}

/// A console whose output arrives in two reads where `after` ends a line
/// of it: the bytes up to there, then the rest.
struct CutAfter {
    console: Console,
    after: &'static str,
    rest: Option<Vec<u8>>,
}

impl Link for CutAfter {
    async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.console.send_bytes(bytes).await
    }

    async fn next_bytes(&mut self, wait: Duration) -> Received {
        if let Some(rest) = self.rest.take() {
            return Received::Data(rest);
        }
        match self.console.next_bytes(wait).await {
            Received::Data(mut d) => {
                let cut = d
                    .windows(self.after.len())
                    .position(|w| w == self.after.as_bytes())
                    .map(|at| at + self.after.len());
                if let Some(at) = cut.filter(|at| *at < d.len()) {
                    self.rest = Some(d.split_off(at));
                }
                Received::Data(d)
            }
            other => other,
        }
    }

    async fn close(self) {}
}

/// The reply to a command sent while the session opens is read whole when
/// a read of it ends on a line that is merely shaped like the prompt: the
/// device's own prompt is known before the first reply is read, so only
/// that ends a reply at once. Cut there, the virtual domains of a FortiGate
/// were never found, and every reply after was one command out of step.
#[tokio::test]
async fn a_line_shaped_like_the_prompt_does_not_end_a_reply_read_while_opening() {
    let console = Console::new("LAB-FW # ")
        .greeting("LAB-FW # ")
        .reply(
            "get system status",
            "Version: FortiGate-60F v7.4.4,build0001,240101 (GA.M)\n\
             Hostname: LAB-FW\n\
             Branch point: rack #\n\
             Virtual domain configuration: multiple\n\
             Current HA mode: standalone",
        )
        .reply(
            "diagnose sys vd list",
            "name=root/root index=0\nname=lab/lab index=3",
        );
    let t = console.typed();
    let mut l = live_on(
        catalog_session("fortios"),
        CutAfter {
            console,
            after: "Branch point: rack #",
            rest: None,
        },
    );
    l.prepare().await.unwrap();
    assert!(l.has_contexts, "the virtual domains line was not read");
    assert_eq!(l.contexts, ["lab", "root"]);
    assert_eq!(said(&t), ["get system status", "diagnose sys vd list"]);
}

/// A banner with no answer (ProCurve's "Press any key to continue") gets
/// a bare line end; an answer the vocabulary does not pass (PAN-OS's
/// `yes`, given at the SSH login) is never typed in the shell.
#[tokio::test]
async fn a_banner_without_an_answer_gets_a_line_end_and_a_login_answer_is_not_typed() {
    let console = Console::new("SW1# ").greeting("Press any key to continue");
    let t = console.typed();
    let mut l = live(catalog_session("aoss"), console);
    l.answer_banner().await.unwrap();
    assert_eq!(typed(&t), [""]);
    let console = Console::new("sim@PA-1> ")
        .greeting("Do you accept and acknowledge the statement above? (yes/no) : ");
    let t = console.typed();
    let mut l = live(catalog_session("panos"), console);
    l.answer_banner().await.unwrap();
    assert!(typed(&t).is_empty(), "{:?}", typed(&t));
}

/// `ansi`: colour and cursor codes are taken out of every chunk read, the
/// prompt's and the reply's, as scrapli takes them out.
#[tokio::test]
async fn terminal_codes_are_taken_out_of_the_prompt_and_the_reply() {
    let console = Console::new("\x1b[1;32mSW1\x1b[0m# ").reply(
        "show interface brief",
        "\x1b[1mInterface\x1b[0m  Status\n1/1/1      \x1b[32mup\x1b[0m",
    );
    let mut l = live(ios(), console);
    let (out, _) = l
        .send(
            &allowed("show interface brief"),
            Duration::from_secs(5),
            &[],
        )
        .await
        .unwrap();
    assert_eq!(out, "Interface  Status\n1/1/1      up");
    assert_eq!(l.get_prompt().await.unwrap(), "SW1#");
}

// --------------------------------------------------------- what is not carried

/// A login by key is answered `unsupported`, an unknown transport and a
/// hop that would start over telnet are refused, and a hop command other
/// than the one its dialect spells for the next device is `refused`: each
/// before anything is contacted.
#[tokio::test]
async fn what_the_rust_engine_does_not_carry_is_refused_before_anything_is_contacted() {
    let mut s = RustSession::new(Arc::new(Engine::new("/nonexistent")));
    let auth = Auth {
        username: "u".into(),
        password: "FIXTURE-password".into(),
        enable: None,
        private_key: None,
    };
    let keyed = Auth {
        private_key: Some("/nonexistent/key".into()),
        ..auth.clone()
    };
    assert_eq!(
        s.open_session(
            "b",
            "192.0.2.1",
            22,
            "cisco_ios",
            &keyed,
            &ios(),
            1000,
            1000,
            None,
            "ssh",
            &[]
        )
        .await
        .status,
        "unsupported"
    );
    assert_eq!(
        s.open_session(
            "c",
            "192.0.2.1",
            22,
            "cisco_ios",
            &auth,
            &ios(),
            1000,
            1000,
            None,
            "carrier-pigeon",
            &[]
        )
        .await
        .status,
        "error"
    );
    let hop = |cmd: &str| ViaHop {
        host: "192.0.2.2".into(),
        port: 22,
        known_host_key: None,
        hop_command: cmd.into(),
        jump_login: None,
    };
    let through = [hop("ssh -l u 192.0.2.1")];
    let telnet = s
        .open_session(
            "d",
            "192.0.2.1",
            23,
            "cisco_ios",
            &auth,
            &ios(),
            1000,
            1000,
            None,
            "telnet",
            &through,
        )
        .await;
    assert_eq!(
        (telnet.status.as_str(), telnet.error.as_deref()),
        ("error", Some("a hop starts with an SSH session"))
    );
    for forged in [
        "ssh -l u 192.0.2.1; reload",
        "ssh -l u 192.0.2.9",
        "telnet 192.0.2.1",
        "ssh -l other 192.0.2.1",
    ] {
        let r = s
            .open_session(
                "e",
                "192.0.2.1",
                22,
                "cisco_ios",
                &auth,
                &ios(),
                1000,
                1000,
                None,
                "ssh",
                &[hop(forged)],
            )
            .await;
        assert_eq!(r.status, "refused", "{forged:?}");
    }
    assert!(s.sessions.is_empty());
}

/// Each of the four spellings a hop may send is known for what it is,
/// and only for the next device and the login's own user.
#[test]
fn a_hop_command_is_one_of_the_four_spellings() {
    for d in HopDialect::ALL {
        let plain = d.ssh_command("sim", "127.31.1.2");
        for port in [22, 2222] {
            assert!(is_a_hop(&plain, "sim", "127.31.1.2", port), "{plain}");
        }
        assert!(!is_a_hop(&plain, "sim", "127.31.1.3", 22), "{plain}");
    }
    assert!(!is_a_hop(
        "ssh -l sim -p 22 127.31.1.2",
        "sim",
        "127.31.1.2",
        22
    ));
    assert!(
        !is_a_hop(
            "ssh -l sim 127.31.1.2;reload",
            "sim",
            "127.31.1.2;reload",
            22
        ),
        "an address that is not one is refused"
    );
}

/// A hop command may name the port the run logs in on, as the client of the
/// device it is typed on takes it, and no other.
#[test]
fn a_hop_command_names_the_runs_own_port_and_no_other() {
    for os in [
        "cisco_ios",
        "cisco_iosxr",
        "arista_eos",
        "juniper_junos",
        "fortios",
        "cumulus",
    ] {
        let named = crate::run::hop_command_on(os, "sim", "127.31.1.2", 2222).unwrap();
        assert!(named.contains("2222"), "{os}: {named}");
        assert!(is_a_hop(&named, "sim", "127.31.1.2", 2222), "{os}: {named}");
        for port in [22, 2223] {
            assert!(
                !is_a_hop(&named, "sim", "127.31.1.2", port),
                "{os}: {named}"
            );
        }
        assert_eq!(
            crate::run::hop_command_on(os, "sim", "127.31.1.2", 22),
            crate::run::hop_command(os, "sim", "127.31.1.2"),
            "{os}: on 22 nothing is said of a port"
        );
    }
    // Not documented to take one: the command names none, as before.
    assert_eq!(
        crate::run::hop_command_on("cisco_nxos", "sim", "127.31.1.2", 2222).as_deref(),
        Some("ssh -l sim 127.31.1.2")
    );
}

/// A device that sends what it was given, one chunk at a time, whatever
/// is typed.
struct Chunks(VecDeque<Vec<u8>>);

impl Link for Chunks {
    async fn send_bytes(&mut self, _bytes: &[u8]) -> Result<(), String> {
        Ok(())
    }

    async fn next_bytes(&mut self, _wait: Duration) -> Received {
        match self.0.pop_front() {
            Some(d) => Received::Data(d),
            None => Received::Quiet,
        }
    }

    async fn close(self) {}
}

/// The first device of a hop that sends its banner in a packet of its
/// own, a frame of `#` lines among it, before its prompt: the prompt it
/// is left from is the line it draws last and leaves open, never a line
/// of the banner, which would not tell its own prompt coming back from
/// the far device's.
#[tokio::test]
async fn the_first_prompt_of_a_hop_is_never_a_banner_line() {
    let banner = b"\r\n##########\r\n# lab #\r\n##########\r\nAuthorized access only\r\n".to_vec();
    let mut jump = Chunks(VecDeque::from([banner, b"CORE-1#".to_vec()]));
    let from = first_prompt(&mut jump, &Patterns::default(), Duration::from_secs(1))
        .await
        .unwrap();
    assert_eq!(from, "CORE-1#");

    // A banner line of marks alone that ends a packet, still open, is not
    // taken either: a prompt names something.
    let mut split = Chunks(VecDeque::from([
        b"\r\nWelcome\r\n##########".to_vec(),
        b"\r\nCORE-1#".to_vec(),
    ]));
    let from = first_prompt(&mut split, &Patterns::default(), Duration::from_secs(1))
        .await
        .unwrap();
    assert_eq!(from, "CORE-1#");

    // A prompt alone is taken as it is drawn.
    let mut plain = Chunks(VecDeque::from([b"\r\nCORE-1#".to_vec()]));
    assert_eq!(
        first_prompt(&mut plain, &Patterns::default(), Duration::from_secs(1))
            .await
            .unwrap(),
        "CORE-1#"
    );
}

/// Every catalog's closing steps are inside the session-step vocabulary:
/// one outside it is refused before it is typed, and the Rust session
/// would close the channel without logging out.
#[test]
fn every_catalog_s_closing_steps_are_inside_the_session_vocabulary() {
    let dir = format!("{}/../../resources/catalog", env!("CARGO_MANIFEST_DIR"));
    let mut refused = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "yaml") {
            continue;
        }
        let os = path.file_stem().unwrap().to_string_lossy().into_owned();
        let session = catalog_session(&os);
        let mut specs = vec![session.clone()];
        specs.extend(
            session
                .get("variants")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        );
        for spec in specs {
            let on_close = spec.get("on_close").cloned().unwrap_or(Value::Null);
            let steps = match &on_close {
                Value::Object(o) => strings(o.get("steps").unwrap_or(&Value::Null)),
                other => strings(other),
            };
            refused.extend(
                steps
                    .into_iter()
                    .filter(|s| SessionStep::new(s).is_err())
                    .map(|s| format!("{os}: {s:?}")),
            );
        }
    }
    assert!(
        refused.is_empty(),
        "closing steps the session-step vocabulary refuses: {refused:?}"
    );
}

// ------------------------------------------- patience: the echo and the reply

/// A device on the test's clock (a paused one): each write is answered
/// with the chunks scripted for it, each after its delay from the one
/// before, and nothing once the script runs out. When each write was made
/// is kept.
struct Timed {
    answers: VecDeque<Vec<(Duration, Vec<u8>)>>,
    due: VecDeque<Stamped>,
    writes: Arc<Mutex<Vec<Stamped>>>,
}

/// Bytes and the moment they were sent or are due.
type Stamped = (Instant, Vec<u8>);

impl Timed {
    /// Per write, its chunks as (milliseconds after the one before, bytes).
    fn new(answers: Vec<Vec<(u64, Vec<u8>)>>) -> Timed {
        Timed {
            answers: answers
                .into_iter()
                .map(|a| {
                    a.into_iter()
                        .map(|(ms, b)| (Duration::from_millis(ms), b))
                        .collect()
                })
                .collect(),
            due: VecDeque::new(),
            writes: Arc::default(),
        }
    }

    /// The same device sending `bytes` unasked, `ms` after now: what it
    /// draws once logged in, before anything is typed. In the order of
    /// their times.
    fn first(mut self, ms: u64, bytes: &[u8]) -> Timed {
        let at = Instant::now() + Duration::from_millis(ms);
        self.due.push_back((at, bytes.to_vec()));
        self
    }
}

impl Link for Timed {
    async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let now = Instant::now();
        self.writes.lock().unwrap().push((now, bytes.to_vec()));
        let mut at = now;
        for (delay, chunk) in self.answers.pop_front().unwrap_or_default() {
            at += delay;
            let i = self.due.iter().take_while(|(t, _)| *t <= at).count();
            self.due.insert(i, (at, chunk));
        }
        Ok(())
    }

    async fn next_bytes(&mut self, wait: Duration) -> Received {
        let until = Instant::now() + wait;
        match self.due.front() {
            Some((at, _)) if *at <= until => {
                tokio::time::sleep_until(*at).await;
                Received::Data(self.due.pop_front().unwrap().1)
            }
            _ => {
                tokio::time::sleep_until(until).await;
                Received::Quiet
            }
        }
    }

    async fn close(self) {}
}

/// A log message printed in the middle of the echo: the device redraws
/// the rest of the line after it, so the command never appears as one
/// unbroken run. Its characters all came, in order; the command is run.
#[tokio::test]
async fn an_echo_broken_by_a_log_message_still_lets_the_command_run() {
    let cmd = "show ip ospf interface brief";
    let link = Replay::new(&[
        &[b"sh\r\n*Mar  1 00:00:01.123: %LINK-3-UPDOWN: Interface Gi1/0/2, changed state to up\r\now ip ospf interface brief"],
        &[b"\r\nInterface    PID   Area\r\nGi1/0/1      1     0\r\nSW1#"],
    ]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(ios(), link);
    let (out, _) = l
        .send(&allowed(cmd), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out, "Interface    PID   Area\nGi1/0/1      1     0");
    assert_eq!(written.lock().unwrap().len(), 2);
}

/// An echo matched only loosely is taken once two seconds have passed
/// with nothing more coming, not at once: a device still drawing the echo
/// is given the time to finish it.
#[tokio::test(start_paused = true)]
async fn a_loose_echo_is_taken_only_after_two_seconds() {
    let cmd = "show ip ospf interface brief";
    let link = Timed::new(vec![
        vec![(
            0,
            b"sh\r\n%LINK-3-UPDOWN: Gi1/0/2 up\r\now ip ospf interface brief".to_vec(),
        )],
        vec![(0, b"\r\nGi1/0/1  1  0\r\nSW1#".to_vec())],
    ]);
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(ios(), link);
    let started = Instant::now();
    let (out, _) = l
        .send(&allowed(cmd), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out, "Gi1/0/1  1  0");
    let line_end = writes.lock().unwrap()[1].0 - started;
    assert!(
        line_end >= Duration::from_secs(2) && line_end < Duration::from_secs(3),
        "{line_end:?}"
    );
}

/// A command that is never echoed is given up on within ten seconds,
/// however long the command itself may take: what has not echoed has not
/// been taken.
#[tokio::test(start_paused = true)]
async fn an_echo_that_never_comes_is_given_up_on_within_ten_seconds() {
    let mut l = live_on(ios(), Timed::new(vec![]));
    let started = Instant::now();
    let s = stall_of(
        l.send(
            &allowed("show running-config"),
            Duration::from_secs(120),
            &[],
        )
        .await
        .unwrap_err(),
    );
    assert_eq!(s.phase, "echo");
    let took = started.elapsed();
    assert!(
        took >= Duration::from_secs(10) && took < Duration::from_secs(11),
        "{took:?}"
    );
}

/// The reply of a command `n` lines long, one line every five seconds
/// after the echo, the prompt five seconds after the last.
fn slow_reply(cmd: &str, n: usize, prompt: bool) -> Timed {
    let mut chunks: Vec<(u64, Vec<u8>)> = (0..n)
        .map(|i| (5000, format!("\r\nGi1/0/{i}  up").into_bytes()))
        .collect();
    if prompt {
        chunks.push((5000, b"\r\nSW1#".to_vec()));
    }
    Timed::new(vec![vec![(0, cmd.as_bytes().to_vec())], chunks])
}

/// A device that keeps sending, a line every five seconds for fifty, then
/// its prompt: the command's thirty seconds are how long nothing may
/// arrive, not how long the reply may take.
#[tokio::test(start_paused = true)]
async fn a_reply_still_arriving_is_not_cut_at_the_command_s_wait() {
    let cmd = "show interfaces status";
    let mut l = live_on(ios(), slow_reply(cmd, 10, true));
    let started = Instant::now();
    let (out, _) = l
        .send(&allowed(cmd), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out.lines().count(), 10, "{out}");
    assert!(out.ends_with("Gi1/0/9  up"), "{out}");
    assert!(started.elapsed() >= Duration::from_secs(55));
}

/// A device that echoes and then sends nothing times out once the
/// command's wait has passed in silence.
#[tokio::test(start_paused = true)]
async fn a_device_silent_after_the_echo_times_out_at_the_idle_limit() {
    let cmd = "show interfaces status";
    let mut l = live_on(ios(), slow_reply(cmd, 0, false));
    let started = Instant::now();
    let s = stall_of(
        l.send(&allowed(cmd), Duration::from_secs(30), &[])
            .await
            .unwrap_err(),
    );
    assert_eq!(s.phase, "prompt");
    let took = started.elapsed();
    assert!(
        took >= Duration::from_secs(30) && took < Duration::from_secs(31),
        "{took:?}"
    );
}

/// A reply that never ends (a pager drawing itself again and again) stops
/// at the overall limit, three times the command's wait, and says that
/// was the limit it reached.
#[tokio::test(start_paused = true)]
async fn a_reply_that_never_ends_stops_at_the_overall_limit() {
    let cmd = "show interfaces status";
    let mut l = live_on(ios(), slow_reply(cmd, 1000, false));
    let started = Instant::now();
    let s = stall_of(
        l.send(&allowed(cmd), Duration::from_secs(30), &[])
            .await
            .unwrap_err(),
    );
    assert_eq!(s.phase, "overall");
    let took = started.elapsed();
    assert!(
        took >= Duration::from_secs(90) && took < Duration::from_secs(91),
        "{took:?}"
    );
    assert!(l.stall_record(&s)["tail"]
        .as_str()
        .unwrap()
        .ends_with("  up"));
}

// ------------------------------------------------ the prompt seen at open

/// A line shaped like a prompt in the middle of a reply (a banner quoting
/// another device's prompt) neither ends the reply nor is taken out of it,
/// once the session knows its own prompt: whether the reply arrives in
/// one piece or a packet ends just after that line.
#[tokio::test]
async fn a_prompt_shaped_line_inside_a_reply_does_not_end_it() {
    let split: &[&[u8]] = &[
        b"\r\nbanner motd ^C\r\ncore-1#\r\n",
        b"^C\r\nend\r\nedge-9#",
    ];
    let whole: &[&[u8]] = &[b"\r\nbanner motd ^C\r\ncore-1#\r\n^C\r\nend\r\nedge-9#"];
    for (answer_more, reply) in [(false, split), (false, whole), (true, split)] {
        let link = Replay::new(&[&[b"\r\nedge-9#"], &[b"show running-config"], reply]);
        let mut spec = ios();
        spec["paging"] = json!({"answer_more": answer_more});
        let mut l = live_on(spec, link);
        assert_eq!(l.get_prompt().await.unwrap(), "edge-9#");
        let (out, _) = l
            .send(
                &allowed("show running-config"),
                Duration::from_secs(30),
                &[],
            )
            .await
            .unwrap();
        assert_eq!(
            out,
            "banner motd ^C\ncore-1#\n^C\nend",
            "paged {answer_more}, {} chunks",
            reply.len()
        );
    }
}

/// A message the device printed just after its own prompt, read in the
/// same chunk (a log line on a session that shows them): the prompt was
/// drawn, so the reply ends once nothing more comes, rather than waiting
/// out the command's whole wait. The
/// session's prompt stays what it was.
#[tokio::test]
async fn a_message_just_after_the_session_s_own_prompt_still_ends_the_reply() {
    let link = Replay::new(&[
        &[b"\r\nSW1#"],
        &[b"show version"],
        &[b"\r\nVersion 1.0\r\nSW1#\r\n%SYS-5-CONFIG_I: Configured from console by vty0\r\n"],
        &[b"show clock"],
        &[b"\r\n12:00\r\nSW1#"],
    ]);
    let mut l = live_on(ios(), link);
    l.get_prompt().await.unwrap();
    let (out, _) = l
        .send(&allowed("show version"), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(
        out,
        "Version 1.0\n\n%SYS-5-CONFIG_I: Configured from console by vty0"
    );
    assert_eq!(l.seen_prompt.as_deref(), Some("SW1#"));
    assert_eq!(l.changes_said(), None);
    let (out, _) = l
        .send(&allowed("show clock"), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out, "12:00");
}

/// A blank prompt is never the session's: every reply would end on it.
#[test]
fn a_blank_prompt_is_never_taken_as_the_session_s() {
    let mut l = live_on(ios(), Replay::new(&[]));
    l.adopt(" \n".into(), true);
    assert_eq!(l.seen_prompt, None);
    l.adopt("SW1#".into(), false);
    l.adopt(String::new(), true);
    assert_eq!(l.seen_prompt.as_deref(), Some("SW1#"));
    assert_eq!(l.changes_said(), None);
}

/// A prompt that changes under a command (the device renamed, a
/// privilege dropped) ends the reply once nothing more comes, is the
/// session's prompt from then on, and is said: the commands after it run.
#[tokio::test]
async fn a_prompt_that_changes_under_a_command_is_learned_and_said() {
    let link = Replay::new(&[
        &[b"\r\nedge-9#"],
        &[b"show version"],
        &[b"\r\nVersion 1.0\r\nedge-10#"],
        &[b"show clock"],
        &[b"\r\n12:00:00.000 UTC Mon Jan 1 2024\r\nedge-10#"],
    ]);
    let mut l = live_on(ios(), link);
    l.get_prompt().await.unwrap();
    let (out, _) = l
        .send(&allowed("show version"), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out, "Version 1.0");
    assert_eq!(
        l.changes_said(),
        Some(json!([{"from": "edge-9#", "to": "edge-10#"}]))
    );
    assert_eq!(l.seen_prompt.as_deref(), Some("edge-10#"));
    let (out, _) = l
        .send(&allowed("show clock"), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out, "12:00:00.000 UTC Mon Jan 1 2024");
    assert_eq!(l.changes_said(), None, "said once");
}

/// A reply that ends on a line only shaped like the prompt waits a moment
/// for more before it is taken as whole; one that ends on the session's
/// own prompt is taken at once.
#[tokio::test(start_paused = true)]
async fn only_a_prompt_that_is_not_the_session_s_own_waits_for_more() {
    let link = Timed::new(vec![
        vec![(0, b"\r\nedge-9#".to_vec())],
        vec![(0, b"show version".to_vec())],
        vec![(0, b"\r\nVersion 1.0\r\nedge-9#".to_vec())],
        vec![(0, b"show clock".to_vec())],
        vec![(0, b"\r\n12:00\r\nedge-10#".to_vec())],
    ]);
    let mut l = live_on(ios(), link);
    l.get_prompt().await.unwrap();
    let started = Instant::now();
    l.send(&allowed("show version"), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "{:?}",
        started.elapsed()
    );
    let started = Instant::now();
    let (out, _) = l
        .send(&allowed("show clock"), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out, "12:00");
    let took = started.elapsed();
    assert!(
        took >= PROMPT_SETTLE && took < PROMPT_SETTLE + Duration::from_millis(100),
        "{took:?}"
    );
}

/// A prompt that counts the commands typed in its session is the session's
/// own after each of them: the reply is taken at once, and no change of the
/// prompt is said. Another switch's prompt is still waited on.
#[tokio::test(start_paused = true)]
async fn a_prompt_that_counts_commands_is_the_session_s_own_after_each() {
    let spec = json!({
        "prompt_pattern": r"^(\*\s?)?[\w.\-]+(\.\d+)?\s?[>#]\s?$",
        "prompt_counts_commands": {"source": "a test"},
    });
    let link = Timed::new(vec![
        vec![(0, b"\r\nACC-1.3 # ".to_vec())],
        vec![(0, b"show version".to_vec())],
        vec![(0, b"\r\nVersion 1.0\r\nACC-1.4 # ".to_vec())],
        vec![(0, b"show clock".to_vec())],
        vec![(0, b"\r\n12:00\r\n* ACC-1.5 # ".to_vec())],
    ]);
    let mut l = live_on(spec, link);
    l.get_prompt().await.unwrap();
    let started = Instant::now();
    for (command, reply) in [("show version", "Version 1.0"), ("show clock", "12:00")] {
        let (out, _) = l
            .send(&allowed(command), Duration::from_secs(30), &[])
            .await
            .unwrap();
        assert_eq!(out, reply);
    }
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(l.seen_prompt.as_deref(), Some("* ACC-1.5 #"));
    assert_eq!(l.changes_said(), None);
}

/// The same where paging stayed on and one long reply follows another: each
/// ends at once on the prompt with its command counted.
#[tokio::test(start_paused = true)]
async fn paged_replies_end_on_a_prompt_that_counts_commands_one_after_another() {
    let spec = json!({
        "prompt_pattern": r"^(\*\s?)?[\w.\-]+(\.\d+)?\s?[>#]\s?$",
        "prompt_counts_commands": {"source": "a test"},
    });
    let page = |text: &str| vec![(0, format!("\r\n{text}\r\n --More-- ").into_bytes())];
    let link = Timed::new(vec![
        vec![(0, b"\r\nACC-1.6 # ".to_vec())],
        vec![(0, b"show ports information".to_vec())],
        page("port 1"),
        vec![(0, b"\r          \rport 2\r\nACC-1.7 # ".to_vec())],
        vec![(0, b"show fdb".to_vec())],
        page("mac 1"),
        vec![(0, b"\r          \rmac 2\r\nACC-1.8 # ".to_vec())],
        vec![(0, b"show version".to_vec())],
        // The count goes on by itself where the device counts a page.
        page("one"),
        vec![(0, b"\r          \rtwo\r\n* ACC-1.11 # ".to_vec())],
    ]);
    let mut l = live_on(spec, link);
    l.get_prompt().await.unwrap();
    let started = Instant::now();
    for (command, reply) in [
        ("show ports information", "port 1\nport 2"),
        ("show fdb", "mac 1\nmac 2"),
        ("show version", "one\ntwo"),
    ] {
        let (out, _) = l
            .send(&allowed(command), Duration::from_secs(30), &[])
            .await
            .unwrap();
        assert_eq!(out, reply);
    }
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(l.seen_prompt.as_deref(), Some("* ACC-1.11 #"));
    assert_eq!(l.changes_said(), None);
}

/// A context step that changes the prompt, where the catalog asks for no
/// prompt after it: the step ends on the new prompt, which is the
/// session's from then on, so the commands after it end at once on it.
/// An expected change is not said as one.
#[tokio::test]
async fn a_context_step_that_changes_the_prompt_leaves_the_session_on_the_new_one() {
    let mut spec = asa();
    spec["contexts"]["reprompt"] = json!(false);
    let console = asa_console().reply("show version", "Cisco Adaptive Security Appliance");
    let mut l = live(spec, console);
    l.prepare().await.unwrap();
    assert_eq!(l.get_prompt().await.unwrap(), "ASA#");
    l.switch(Some("CUST-A")).await.unwrap();
    assert_eq!(l.seen_prompt.as_deref(), Some("ASA/CUST-A#"));
    let (out, _) = l
        .send(&allowed("show version"), Duration::from_secs(30), &[])
        .await
        .unwrap();
    assert_eq!(out, "Cisco Adaptive Security Appliance");
    l.switch(None).await.unwrap();
    assert_eq!(l.seen_prompt.as_deref(), Some("ASA#"));
    assert_eq!(l.changes_said(), None);
}

// ------------------------------------------- carrying on after a timeout

/// The writes and answers of a session whose prompt is `SW1#`: the prompt
/// found, then `cmd` echoed and its line end answered with nothing, then
/// two line ends answered with `first` and `second`, then `show version`.
fn stalls_then(first: &[u8], second: &[u8]) -> Replay {
    let cmd: &[u8] = b"show ip ospf interface brief";
    Replay::new(&[
        &[b"\r\nSW1#"],
        &[cmd],
        &[],
        &[first],
        &[second],
        &[b"show version"],
        &[b"\r\nVersion 1.0\r\nSW1#"],
    ])
}

async fn stall_ospf<L: Link>(l: &mut Live<L>) -> Stalled {
    l.get_prompt().await.unwrap();
    stall_of(
        l.send(
            &allowed("show ip ospf interface brief"),
            Duration::from_secs(30),
            &[],
        )
        .await
        .unwrap_err(),
    )
}

/// A command that timed out in silence, on a session that answers a line
/// end with its prompt, and a second with its prompt and nothing else:
/// the session carries on, and the next command runs on it.
#[tokio::test]
async fn a_session_that_answers_after_a_timeout_carries_on() {
    for first in [
        &b"\r\nSW1#"[..],
        // What was left of the stalled reply, then its prompt.
        b"\r\nGi1/0/1   1   0   192.0.2.1/30\r\nSW1#",
    ] {
        let link = stalls_then(first, b"\r\nSW1#");
        let written = Arc::clone(&link.written);
        let mut l = live_on(ios(), link);
        let s = stall_ospf(&mut l).await;
        assert_eq!(s.phase, "prompt");
        assert!(l.carries_on_after(&s).await);
        let (out, _) = l
            .send(&allowed("show version"), Duration::from_secs(30), &[])
            .await
            .unwrap();
        assert_eq!(out, "Version 1.0");
        // Only line ends were sent to bring it back.
        let w = written.lock().unwrap();
        assert_eq!(w[3], b"\n");
        assert_eq!(w[4], b"\n");
    }
}

/// Anything before the second prompt (output still arriving), or no
/// second prompt at all, and the session is closed as before.
#[tokio::test]
async fn a_session_still_sending_after_a_timeout_does_not_carry_on() {
    let link = stalls_then(b"\r\nSW1#", b"\r\nGi1/0/2   1   0\r\nSW1#");
    let mut l = live_on(ios(), link);
    let s = stall_ospf(&mut l).await;
    assert!(!l.carries_on_after(&s).await);

    let link = stalls_then(b"\r\nSW1#", b"");
    let mut l = live_on(ios(), link);
    let s = stall_ospf(&mut l).await;
    assert!(!l.carries_on_after(&s).await);
}

/// Nothing is sent to carry on where the session's own prompt is not
/// known, nor after a stall that was not a silence after the line end.
#[tokio::test]
async fn carrying_on_is_tried_only_after_a_silence_on_a_known_prompt() {
    let cmd = "show ip ospf interface brief";
    let link = Replay::new(&[&[cmd.as_bytes()], &[]]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(ios(), link);
    let s = stall_of(
        l.send(&allowed(cmd), Duration::from_secs(30), &[])
            .await
            .unwrap_err(),
    );
    assert!(!l.carries_on_after(&s).await);
    assert_eq!(written.lock().unwrap().len(), 2, "nothing more was sent");

    let link = Replay::new(&[&[b"\r\nSW1#"], &[b"\r\n% Session idle"]]);
    let written = Arc::clone(&link.written);
    let mut l = live_on(ios(), link);
    l.get_prompt().await.unwrap();
    let s = stall_of(
        l.send(&allowed(cmd), Duration::from_secs(30), &[])
            .await
            .unwrap_err(),
    );
    assert_eq!(s.phase, "echo");
    assert!(!l.carries_on_after(&s).await);
    assert_eq!(written.lock().unwrap().len(), 2, "nothing more was sent");
}

/// A device that never answers the line ends is given up on within ten
/// seconds, and the session is closed as before.
#[tokio::test(start_paused = true)]
async fn a_session_that_never_answers_after_a_timeout_is_given_up_within_ten_seconds() {
    let mut l = live_on(ios(), Wedged);
    l.seen_prompt = Some("SW1#".into());
    let s = Stalled::new("no prompt".into());
    let started = Instant::now();
    assert!(!l.carries_on_after(&s).await);
    assert!(
        started.elapsed() <= CARRY_ON_WAIT,
        "{:?}",
        started.elapsed()
    );

    // One that answers the first line end and then stays silent.
    let link = Timed::new(vec![vec![(0, b"\r\nSW1#".to_vec())]]);
    let mut l = live_on(ios(), link);
    l.seen_prompt = Some("SW1#".into());
    let started = Instant::now();
    assert!(!l.carries_on_after(&s).await);
    assert!(
        started.elapsed() <= CARRY_ON_WAIT,
        "{:?}",
        started.elapsed()
    );
}

// ------------------------------------------- a secret asked for again, timed

/// The refusal is said once nothing has followed the second question for
/// a moment, not when the step's fifteen seconds have run out, and
/// nothing is written after the secret's line end.
#[tokio::test(start_paused = true)]
async fn a_secret_asked_for_again_is_refused_within_a_moment() {
    let link = Timed::new(vec![
        vec![(0, b"\r\nSW1>".to_vec())],
        vec![(0, b"enable".to_vec())],
        vec![(0, b"\r\nPassword: ".to_vec())],
        vec![],
        vec![(200, b"\r\nPassword: ".to_vec())],
    ]);
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(ios(), link);
    let started = Instant::now();
    let e = l.acquire_privilege().await.unwrap_err();
    assert_eq!(e.status(), "auth", "{}", e.message());
    let took = started.elapsed();
    let most = PROMPT_SETTLE + Duration::from_millis(300);
    assert!(took >= PROMPT_SETTLE && took < most, "{took:?}");
    let writes = writes.lock().unwrap();
    assert_eq!(writes.len(), 5, "something was typed after the secret");
    let secrets = writes
        .iter()
        .filter(|(_, w)| w.as_slice() == SECRET.as_bytes())
        .count();
    assert_eq!(secrets, 1);
}

// ------------------------------- the prompt a device draws at a line end

/// The prompt a device draws is the last one in what arrives, on the line
/// it leaves open. A line of the message of the day shaped like a prompt
/// (another device's, quoted in a notice) is not it, whether it comes in
/// the same read as the prompt or ends a read of its own.
#[tokio::test]
async fn a_prompt_shaped_line_of_the_message_of_the_day_is_not_the_prompt() {
    let together: &[&[u8]] = &[b"\r\nlab-core-1#\r\nAuthorised users only\r\n\r\nedge-9>"];
    let apart: &[&[u8]] = &[
        b"\r\nlab-core-1#\r\n",
        b"Authorised users only\r\n",
        b"\r\nedge-9>",
    ];
    for chunks in [together, apart] {
        let mut l = live_on(ios(), Replay::new(&[chunks]));
        assert_eq!(
            l.get_prompt().await.unwrap(),
            "edge-9>",
            "{} chunks",
            chunks.len()
        );
        assert_eq!(l.seen_prompt.as_deref(), Some("edge-9>"));
    }
}

/// Taken for the prompt, such a line showed a privilege the session did
/// not have: a session at `>` was thought to be at `#`, and no `enable`
/// was typed.
#[tokio::test]
async fn a_message_of_the_day_does_not_hide_the_privilege_to_raise() {
    let console = ios_console().greeting("\r\nlab-core-1#\r\nAuthorised users only\r\n");
    let t = console.typed();
    let mut l = live(ios(), console);
    l.acquire_privilege().await.unwrap();
    assert_eq!(said(&t), ["enable", SECRET]);
    assert_eq!(l.seen_prompt.as_deref(), Some("SW1#"));
}

/// A prompt the device printed a message after (a log line, on a session
/// that shows them) is still found, once nothing more has come for a
/// moment; a prompt alone is taken at once.
#[tokio::test(start_paused = true)]
async fn a_prompt_with_a_message_after_it_is_taken_after_a_moment() {
    let link = Timed::new(vec![vec![(
        0,
        b"\r\nSW1#\r\n%SYS-5-CONFIG_I: Configured from console by vty0\r\n".to_vec(),
    )]]);
    let mut l = live_on(ios(), link);
    let started = Instant::now();
    assert_eq!(l.get_prompt().await.unwrap(), "SW1#");
    let took = started.elapsed();
    assert!(
        took >= PROMPT_SETTLE && took < PROMPT_SETTLE + Duration::from_millis(100),
        "{took:?}"
    );

    let link = Timed::new(vec![vec![(0, b"\r\nSW1#".to_vec())]]);
    let mut l = live_on(ios(), link);
    let started = Instant::now();
    assert_eq!(l.get_prompt().await.unwrap(), "SW1#");
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "{:?}",
        started.elapsed()
    );
}

/// A prompt the device printed more than a search window of text after
/// (log lines, on a session that shows them) is still the prompt, whether
/// that text came in the same read or in reads after it. Looked for in the
/// last thousand bytes alone, it was never found: the wait ran its thirty
/// seconds and the open was a timeout.
#[tokio::test(start_paused = true)]
async fn a_prompt_with_a_long_message_after_it_is_still_found() {
    let line = "%LINK-3-UPDOWN: Interface GigabitEthernet1/0/1, changed state to up\r\n";
    let most = PROMPT_SETTLE + Duration::from_millis(100);

    let mut together = b"\r\nSW1#\r\n".to_vec();
    together.extend(line.repeat(30).as_bytes());
    assert!(together.len() > 2000);
    let mut l = live_on(ios(), Timed::new(vec![vec![(0, together)]]));
    let started = Instant::now();
    assert_eq!(l.get_prompt().await.unwrap(), "SW1#");
    let took = started.elapsed();
    assert!(took >= PROMPT_SETTLE && took < most, "{took:?}");
    assert_eq!(l.seen_prompt.as_deref(), Some("SW1#"));

    // The prompt in one read, the lines after it in six more.
    let mut apart = vec![(0, b"\r\nSW1#\r\n".to_vec())];
    apart.extend((0..6).map(|_| (100, line.repeat(5).into_bytes())));
    let mut l = live_on(ios(), Timed::new(vec![apart]));
    let started = Instant::now();
    assert_eq!(l.get_prompt().await.unwrap(), "SW1#");
    let took = started.elapsed();
    let lines = Duration::from_millis(600);
    assert!(
        took >= lines + PROMPT_SETTLE && took < lines + most,
        "{took:?}"
    );
}

// ----------------------------------------------- a banner and its question

/// A banner with no answer gets its line end once the notice is drawn,
/// not at the login: a switch that throws away what was typed before it
/// asked would wait for a key that never came.
#[tokio::test(start_paused = true)]
async fn a_banner_without_an_answer_gets_its_line_end_once_the_notice_is_drawn() {
    let link = Timed::new(vec![])
        .first(
            500,
            b"\r\nSimulated switch\r\nSoftware revision SIM.16.02\r\n\r\n",
        )
        .first(2500, b"Press any key to continue");
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(catalog_session("aoss"), link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    let writes = writes.lock().unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].1, b"\n");
    let at = writes[0].0 - started;
    assert!(
        at >= Duration::from_millis(2500) && at < Duration::from_millis(2600),
        "{at:?}"
    );
}

/// A switch that is already at its prompt asked for no key, and gets none.
#[tokio::test]
async fn a_switch_already_at_its_prompt_gets_no_key_for_a_banner() {
    let console = Console::new("SW1# ").greeting("\r\nSW1# ");
    let t = console.typed();
    let mut l = live(catalog_session("aoss"), console);
    l.answer_banner().await.unwrap();
    assert!(typed(&t).is_empty(), "{:?}", typed(&t));
}

/// A line of the banner shaped like a prompt, in a read of its own before
/// the question, does not end the wait for the question: the notice is
/// still answered. Taken for the prompt, it left the question unanswered,
/// and a FortiGate ends the session on any key but `a`: the line end that
/// asked for its prompt.
#[tokio::test]
async fn a_prompt_shaped_line_of_a_banner_does_not_leave_its_question_unanswered() {
    let mut console = Console::new("FGT-1 # ")
        .greeting("\r\nLab equipment. Asset tag #\r\n")
        .greeting("Use of this system is recorded.\r\n(Press 'a' to accept):");
    console.awaiting_banner = true;
    let t = console.typed();
    let mut l = live(catalog_session("fortios"), console);
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["key:a", "get system status"]);
}

/// A banner still being drawn is waited for: a question that comes three
/// seconds after the login is answered. Given up on after one second, it
/// was left unanswered.
#[tokio::test(start_paused = true)]
async fn a_banner_question_that_comes_late_is_still_answered() {
    let link = Timed::new(vec![vec![(0, b"a\r\nFGT-1 # ".to_vec())]])
        .first(200, b"\r\nThis is a simulated FortiGate.\r\n")
        .first(3000, b"(Press 'a' to accept):");
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(catalog_session("fortios"), link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    let writes = writes.lock().unwrap();
    assert_eq!(writes.len(), 1, "the question was not answered");
    assert_eq!(writes[0].1, b"a");
    let at = writes[0].0 - started;
    assert!(
        at >= Duration::from_secs(3) && at < Duration::from_millis(3100),
        "{at:?}"
    );
}

/// A device that sends nothing at all once logged in (its prompt was read
/// by the login) is waited on for a second, not five: then nothing is
/// typed where the catalog has an answer, and the line end where it has
/// none.
#[tokio::test(start_paused = true)]
async fn a_silent_device_is_waited_on_for_a_banner_for_a_second() {
    for (os, written) in [("fortios", 0), ("aoss", 1)] {
        let link = Timed::new(vec![]);
        let writes = Arc::clone(&link.writes);
        let mut l = live_on(catalog_session(os), link);
        l.prompt_read_at_login = true;
        let started = Instant::now();
        l.answer_banner().await.unwrap();
        let took = started.elapsed();
        assert!(
            took >= BANNER_QUIET && took < BANNER_QUIET + Duration::from_millis(100),
            "{os}: {took:?}"
        );
        assert_eq!(writes.lock().unwrap().len(), written, "{os}");
    }
}

/// A shell opened over SSH from here has drawn nothing when the session
/// gets it, and one slow to start is silent for more than a second: its
/// banner's question is waited for all the same and answered when it
/// comes, and a banner with no answer gets its line end once the notice
/// is drawn. Given up on after a second, as a device whose prompt the
/// login had read, the first was never answered and the second was typed
/// its line end before it asked.
#[tokio::test(start_paused = true)]
async fn a_shell_slow_to_draw_anything_is_still_asked_its_banner() {
    let link = Timed::new(vec![vec![(0, b"a\r\nFGT-1 # ".to_vec())]]).first(
        2000,
        b"\r\nThis is a simulated FortiGate.\r\n(Press 'a' to accept):",
    );
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(catalog_session("fortios"), link);
    assert!(!l.prompt_read_at_login);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    {
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1, "the question was not answered");
        assert_eq!(writes[0].1, b"a");
        let at = writes[0].0 - started;
        assert!(
            at >= Duration::from_secs(2) && at < Duration::from_millis(2100),
            "{at:?}"
        );
    }

    let link = Timed::new(vec![]).first(2500, b"\r\nSimulated switch\r\nPress any key to continue");
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(catalog_session("aoss"), link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    {
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].1, b"\n");
        let at = writes[0].0 - started;
        assert!(
            at >= Duration::from_millis(2500) && at < Duration::from_millis(2600),
            "{at:?}"
        );
    }

    // Silent to the end of the banner's wait, it is asking nothing: then
    // nothing is typed where the catalog has an answer.
    let link = Timed::new(vec![]);
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(catalog_session("fortios"), link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    let took = started.elapsed();
    assert!(
        took >= BANNER_WAIT && took < BANNER_WAIT + Duration::from_millis(100),
        "{took:?}"
    );
    assert!(writes.lock().unwrap().is_empty());
}

/// A device that goes on drawing and never asks is given up on when the
/// banner's wait has passed, and nothing is typed at it.
#[tokio::test(start_paused = true)]
async fn a_banner_that_never_asks_is_given_up_on_in_time() {
    let link = Timed::new(vec![]).first(200, b"\r\nThis is a simulated FortiGate.\r\n");
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(catalog_session("fortios"), link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    let took = started.elapsed();
    assert!(
        took >= BANNER_WAIT && took < BANNER_WAIT + Duration::from_millis(100),
        "{took:?}"
    );
    assert!(writes.lock().unwrap().is_empty());
}

/// `banner` at the SSH login (PAN-OS, from documentation): a notice the
/// firewall has accepted before any shell takes the catalog's answer with
/// the login. A key pressed in the shell is not such an answer, and
/// nothing of more than one line is carried.
#[test]
fn a_notice_accepted_at_the_ssh_login_takes_the_catalog_s_answer_built_from_documentation() {
    let at_login = login_banner(&catalog_session("panos")).expect("PAN-OS's notice has an answer");
    assert_eq!(
        (at_login.prompt.as_str(), at_login.answer.as_str()),
        ("Do you accept", "yes")
    );
    assert_eq!(login_banner(&catalog_session("aoss")), None);
    assert_eq!(login_banner(&catalog_session("cisco_ios")), None);
    for (prompt, answer) in [("Do you accept", "yes\nreload"), ("Do you\naccept", "yes")] {
        let spec = json!({"banner": {"prompt": prompt, "answer": answer}});
        assert_eq!(login_banner(&spec), None, "{prompt:?} {answer:?}");
    }
}

// ------------------------------- the banner of a device not yet known

/// What a run hands the session that is opened to find out what a device
/// is: the banner of every catalog.
fn recognising_spec() -> Value {
    let dir = format!("{}/../../resources/catalog", env!("CARGO_MANIFEST_DIR"));
    let catalogs = corelens_catalog::load_dir(std::path::Path::new(&dir)).unwrap();
    crate::run::fingerprint_spec(&catalogs)
}

/// The session that finds out what a device is carries to the SSH login
/// the notice of every catalog that has one answered there, and a
/// catalog's own session carries its own alone. A banner with no answer
/// (a key pressed in the shell) is none of them.
#[test]
fn the_session_that_recognises_a_device_carries_every_login_notice() {
    let panos = BannerAnswer {
        prompt: "Do you accept".into(),
        answer: "yes".into(),
    };
    let fortios = BannerAnswer {
        prompt: "(Press 'a' to accept):".into(),
        answer: "a".into(),
    };
    let carried = login_banners(&recognising_spec());
    assert!(carried.contains(&panos), "{carried:?}");
    assert!(carried.contains(&fortios), "{carried:?}");
    assert!(
        !carried.iter().any(|b| b.prompt.contains("any key")),
        "{carried:?}"
    );
    assert_eq!(login_banners(&catalog_session("panos")), [panos]);
    assert!(login_banners(&catalog_session("cisco_ios")).is_empty());
    assert!(login_banners(&json!({})).is_empty());
    // One of more than a line is not carried from there either.
    let spec = json!({"banners": [{"prompt": "Do you accept", "answer": "yes\nreload"}]});
    assert!(login_banners(&spec).is_empty());
}

/// A FortiGate with a banner to accept, not yet known to be one: the
/// session that recognises a device presses the catalog's key at the
/// catalog's question before it ends its first line. Handed no banner, it
/// ended that line at the question, the FortiGate ended the session, and
/// the device was never identified.
#[tokio::test]
async fn the_generic_pass_answers_the_banner_of_a_device_it_does_not_know() {
    let mut console = Console::new("FGT-1 # ")
        .greeting("\r\nUse of this system is recorded.\r\n(Press 'a' to accept):");
    console.awaiting_banner = true;
    let t = console.typed();
    let mut l = live(recognising_spec(), console);
    l.os = "generic".into();
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["key:a", "terminal length 0"]);
}

/// A controller that asks for the user name and the password again in its
/// shell, not yet known to be one (AireOS, from documentation): the
/// session that recognises a device answers the login its catalog's own
/// session would answer, each question only once it is shown, and goes on
/// to its prompt. Handed no login, it ended a line at `User:`, no prompt
/// came, and the controller was never identified.
#[tokio::test]
async fn the_generic_pass_logs_in_again_in_the_shell_of_a_device_it_does_not_know() {
    let console = aireos_console(PASSWORD);
    let t = console.typed();
    let mut l = live(recognising_spec(), console);
    l.os = "generic".into();
    l.prepare().await.unwrap();
    assert_eq!(said(&t), ["user:sim", PASSWORD, "terminal length 0"]);
    assert_eq!(l.get_prompt().await.unwrap(), "(Cisco Controller) >");
}

/// The same session, refused by the controller's shell: the user name
/// asked for again after the password is `auth`, and nothing is typed a
/// second time.
#[tokio::test]
async fn the_generic_pass_refused_by_a_shell_login_is_auth_and_types_nothing_more() {
    let console = aireos_console("FIXTURE-another-password");
    let t = console.typed();
    let mut l = live(recognising_spec(), console);
    l.os = "generic".into();
    let e = l.prepare().await.unwrap_err();
    assert_eq!(e.status(), "auth");
    assert_eq!(said(&t), ["user:sim", PASSWORD]);
    assert!(!e.message().contains(PASSWORD) && !format!("{e:?}").contains(PASSWORD));
}

/// The user name is typed only at a known login's question standing alone
/// on the line the device waits on. A notice that names a user, a line
/// that holds the question among other words, and a device at its prompt
/// are typed nothing of a login; and a session handed no login types none
/// at the question itself.
#[tokio::test]
async fn the_generic_pass_types_a_login_only_at_a_known_login_s_own_question() {
    for greeting in [
        "\r\nLast User: sim from 192.0.2.9\r\nSW1#",
        "\r\nSW1#",
        "\r\nAuthorised User: ",
    ] {
        let console = Console::new("SW1#").greeting(greeting);
        let t = console.typed();
        let mut l = live(recognising_spec(), console);
        l.os = "generic".into();
        l.answer_banner().await.unwrap();
        assert!(said(&t).is_empty(), "{greeting:?}: {:?}", typed(&t));
    }
    let console = aireos_console(PASSWORD);
    let t = console.typed();
    let mut l = live(json!({"banners": []}), console);
    l.os = "generic".into();
    l.answer_banner().await.unwrap();
    assert!(said(&t).is_empty(), "{:?}", typed(&t));
}

/// The same session waits for a known banner's question as a catalog's
/// own session does, and types only what that banner is answered with: a
/// line end for the one with no answer, once it is drawn; nothing at a
/// device at its prompt; nothing at a question whose answer belongs to
/// the SSH login; and it does not wait on a device whose prompt the login
/// has read.
#[tokio::test(start_paused = true)]
async fn the_generic_pass_types_at_a_known_banner_only_what_answers_it() {
    let generic = |link: Timed| {
        let mut l = live_on(recognising_spec(), link);
        l.os = "generic".into();
        l
    };

    let link = Timed::new(vec![]).first(2500, b"\r\nSimulated switch\r\nPress any key to continue");
    let writes = Arc::clone(&link.writes);
    let mut l = generic(link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    {
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].1, b"\n");
        let at = writes[0].0 - started;
        assert!(
            at >= Duration::from_millis(2500) && at < Duration::from_millis(2600),
            "{at:?}"
        );
    }

    let link = Timed::new(vec![]).first(100, b"\r\nSW1# ");
    let writes = Arc::clone(&link.writes);
    let mut l = generic(link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    assert!(writes.lock().unwrap().is_empty());
    assert!(started.elapsed() < Duration::from_millis(200));

    let link = Timed::new(vec![]).first(
        100,
        b"\r\nDo you accept and acknowledge the statement above ? (yes/no) : ",
    );
    let writes = Arc::clone(&link.writes);
    let mut l = generic(link);
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    assert!(writes.lock().unwrap().is_empty());
    let took = started.elapsed();
    assert!(
        took >= BANNER_WAIT && took < BANNER_WAIT + Duration::from_millis(100),
        "{took:?}"
    );

    let link = Timed::new(vec![]);
    let writes = Arc::clone(&link.writes);
    let mut l = generic(link);
    l.prompt_read_at_login = true;
    let started = Instant::now();
    l.answer_banner().await.unwrap();
    assert!(writes.lock().unwrap().is_empty());
    assert_eq!(started.elapsed(), Duration::ZERO);
}

// ------------------------------------------ a key exchange that did not complete

/// An SSH session that did not open because the key exchange started and
/// did not complete says so in a mark of its own, beside the one that says
/// the device's SSH server answered: the caller connects once more with
/// the older algorithms on the first and sends nothing to telnet on the
/// second. Where only the newer algorithms were offered the words name the
/// setting that offers the older ones.
#[test]
fn a_key_exchange_that_did_not_complete_is_marked_for_the_caller() {
    let refused = |legacy: bool, again: bool| {
        ssh_refused(
            "s",
            "192.0.2.10",
            legacy,
            NotOpened {
                error: SshError::KeyExchange {
                    host: "192.0.2.10".into(),
                    again,
                },
                ssh_answered: true,
            },
        )
    };
    let newer = refused(false, false);
    assert_eq!(newer.status, "error");
    assert_eq!(
        newer.extra.get("ssh_key_exchange_refused"),
        Some(&json!(true))
    );
    assert_eq!(newer.extra.get("ssh_answered"), Some(&json!(true)));
    assert_eq!(newer.extra.get("ssh_no_common_algorithm"), None);
    let said = newer.error.unwrap_or_default();
    assert!(
        said.contains("the key exchange did not complete") && said.contains(OLDER_SSH_SETTING),
        "{said}"
    );

    // With the older algorithms offered, and the connection made once
    // more without group exchange, there is no setting left to name.
    let older = refused(true, true);
    assert_eq!(
        older.extra.get("ssh_key_exchange_refused"),
        Some(&json!(true))
    );
    let said = older.error.unwrap_or_default();
    assert!(
        said.contains("did not open a session either") && !said.contains(OLDER_SSH_SETTING),
        "{said}"
    );

    // Any other failure after the device answered carries no such mark.
    let other = ssh_refused(
        "s",
        "192.0.2.10",
        false,
        NotOpened {
            error: SshError::AuthFailed {
                host: "192.0.2.10".into(),
            },
            ssh_answered: true,
        },
    );
    assert_eq!(other.status, "auth");
    assert_eq!(other.extra.get("ssh_key_exchange_refused"), None);
}

// ------------------------------------------------- a shell login's questions

/// A shell login's questions are the line the device waits on. A notice
/// that names a user or a password before the question is drawn is not
/// the question: neither the name nor the password is typed until the
/// device asks for it.
#[tokio::test(start_paused = true)]
async fn a_notice_that_names_the_user_or_the_password_is_not_the_question() {
    let link = Timed::new(vec![
        vec![(0, b"sim".to_vec())],
        vec![
            (0, b"\r\nA password is asked for next.\r\n".to_vec()),
            (2000, b"Password:".to_vec()),
        ],
        vec![],
        vec![(0, b"\r\n(Cisco Controller) >".to_vec())],
    ])
    .first(0, b"\r\n(Cisco Controller)\r\nEvery User: is recorded.\r\n")
    .first(2000, b"User: ");
    let writes = Arc::clone(&link.writes);
    let mut l = live_on(catalog_session("cisco_wlc_aireos"), link);
    let started = Instant::now();
    l.shell_login().await.unwrap();
    let writes = writes.lock().unwrap();
    assert_eq!(writes.len(), 4);
    assert_eq!(writes[0].1, b"sim");
    assert_eq!(writes[2].1, PASSWORD.as_bytes());
    let name_at = writes[0].0 - started;
    assert!(
        name_at >= Duration::from_secs(2),
        "the name was typed at a notice, {name_at:?} in"
    );
    let password_at = writes[2].0 - started;
    assert!(
        password_at >= Duration::from_secs(4),
        "the password was typed at a notice, {password_at:?} in"
    );
}

// ------------------------------------------------ a reply that is given up on

/// A device that echoes a command and then prints without end: lines of
/// text and never a prompt. What was written to it and whether the
/// connection was closed are kept.
struct Flood {
    echo: VecDeque<Vec<u8>>,
    flooding: bool,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
    closed: Arc<Mutex<bool>>,
}

impl Link for Flood {
    async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.written.lock().unwrap().push(bytes.to_vec());
        if bytes == b"\n" {
            self.flooding = true;
            self.echo.push_back(b"\r\n".to_vec());
        } else if !self.flooding {
            self.echo.push_back(bytes.to_vec());
        }
        Ok(())
    }

    async fn next_bytes(&mut self, _wait: Duration) -> Received {
        match self.echo.pop_front() {
            Some(d) => Received::Data(d),
            None if self.flooding => {
                // 64 KB of whole lines, none shaped like a prompt.
                let line = format!("set comment \"{}\"\r\n", "x".repeat(48));
                Received::Data(line.repeat(1024).into_bytes())
            }
            None => Received::Quiet,
        }
    }

    async fn close(self) {
        *self.closed.lock().unwrap() = true;
    }
}

/// A reply given up on because it passed the size cap with no prompt
/// takes the session with it: the device is still printing, and the next
/// command would read the rest of this reply as its own. The session is
/// closed, with nothing more typed into the reply, and the reply says so
/// in words the run reads as a session gone; it does not say the
/// connection was lost, which it was not.
#[tokio::test]
async fn a_reply_past_the_size_cap_closes_the_session_and_says_so() {
    for answer_more in [false, true] {
        let written = Arc::new(Mutex::new(Vec::new()));
        let closed = Arc::new(Mutex::new(false));
        let link = Flood {
            echo: VecDeque::new(),
            flooding: false,
            written: Arc::clone(&written),
            closed: Arc::clone(&closed),
        };
        let mut spec = ios();
        spec["paging"] = json!({"answer_more": answer_more});
        let mut sessions = HashMap::from([("s".to_string(), live_on(spec, link))]);
        let (reply, answered) =
            command_on(&mut sessions, "s", &allowed("show running-config"), 30_000).await;
        assert!(answered.is_none(), "paged {answer_more}");
        assert_eq!(reply.status, "error", "paged {answer_more}");
        let said = reply.error.clone().unwrap_or_default();
        assert!(
            said.contains("32 MB") && said.ends_with("the session is closed"),
            "paged {answer_more}: {said}"
        );
        assert!(!said.contains("connection lost"), "{said}");
        assert_eq!(reply.extra.get("session_closed"), Some(&json!(true)));
        assert!(crate::run::session_went(&reply));
        assert!(sessions.is_empty(), "the session was kept");
        assert!(*closed.lock().unwrap(), "the connection was left open");
        assert_eq!(
            *written.lock().unwrap(),
            [b"show running-config".to_vec(), b"\n".to_vec()],
            "something was typed into a reply still arriving"
        );
    }
}

// ------------------------------------------- the first device of a hop, wedged

/// The line end that asks the first device of a hop for its prompt is
/// given up on in time where the device takes nothing written: over
/// telnet a write has no limit of its own.
#[tokio::test(start_paused = true)]
async fn the_first_device_of_a_hop_that_takes_nothing_written_is_a_timeout() {
    let started = Instant::now();
    let asked = tokio::time::timeout(
        Duration::from_secs(600),
        first_prompt(&mut Wedged, &Patterns::default(), Duration::from_secs(30)),
    )
    .await
    .expect("the write waited past ten minutes");
    let stall = stall_of(asked.unwrap_err());
    assert_eq!(stall.phase, "write", "{stall:?}");
    assert!(started.elapsed() <= WRITE_WAIT, "{:?}", started.elapsed());
}
