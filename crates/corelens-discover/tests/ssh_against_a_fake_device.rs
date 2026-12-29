//! Drives the real SSH client against a fake device.
//!
//! There is no network equipment on the machine this was written on, and the
//! parts of SSH most likely to be wrong — the handshake, the authentication
//! exchange, the Duo pause, reading until a prompt — cannot be checked by
//! feeding text to a parser. So the tests stand up an actual SSH server that
//! behaves like a switch, and point the actual client at it over a real socket.
//!
//! What this proves: the client connects, verifies a host key, survives a
//! password rejection, completes a keyboard-interactive exchange, waits through
//! a second-factor round that returns nothing to type, takes a shell, and reads
//! command output back cleanly.
//!
//! What it does not prove: how any particular vendor's box behaves. A real
//! device has a banner, its own paging quirks, and its own idea of when to
//! echo. That still needs one real device.

use std::sync::Arc;
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use tokio::sync::mpsc;

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{
    open_shell_first_accepted, BannerAnswer, Credentials, Device, Handshake, Secret, Shell,
    SshError, SshOptions, SshProgress,
};

/// How the fake device should behave when asked to authenticate.
#[derive(Clone, Copy, PartialEq)]
enum AuthStyle {
    /// Accepts the password immediately. The simple case.
    PasswordOnly,
    /// Refuses password auth, then runs keyboard-interactive: asks for the
    /// password, then sends a round with no prompts at all — which is what
    /// push-only Duo looks like on the wire — and only then succeeds.
    DuoPush,
    /// Refuses everything.
    AlwaysReject,
    /// Refuses the password by asking for it again, for as long as it is
    /// answered: a device that retries inside the exchange.
    AsksAgain,
    /// Takes no password method. Asks for the password in one hidden
    /// prompt that does not say "password", once more after an answer
    /// that is not the password, and then refuses.
    OtherWords,
    /// Takes no password method, and its first question is a second
    /// factor's: a passcode or a choice.
    PasscodeFirst,
    /// Refuses the password method, then asks one hidden question in
    /// other words.
    OtherWordsAfterPassword,
    /// Takes no password method. Asks for the password, then has a notice
    /// accepted with `yes` before the login goes on.
    NoticeAtLogin,
}

/// One round of keyboard-interactive that asks `prompt`, shown as it is
/// typed or hidden.
fn asks(prompt: &'static str, echo: bool) -> Auth {
    Auth::Partial {
        name: "".into(),
        instructions: "".into(),
        prompts: vec![(prompt.into(), echo)].into(),
    }
}

/// The notice the device with one to accept asks about.
const NOTICE: &str = "Do you accept and acknowledge the statement above ? (yes/no) : ";

/// What one fake device saw, and what its test tells it: its own, so no
/// test reads another's counts.
#[derive(Default)]
struct Seen {
    /// How many times the firewall with a banner to accept was sent `a`.
    accepts_sent: std::sync::atomic::AtomicUsize,
    /// How many times the device that asks again was given a password.
    passwords_given_again: std::sync::atomic::AtomicUsize,
    /// Lets `show slow` finish its answer: the test says when.
    finish_slow: tokio::sync::Notify,
    /// The user name of every login the device was offered.
    users: std::sync::Mutex<Vec<String>>,
    /// What each round of keyboard-interactive was answered with, in
    /// order, by the devices that ask in other words or have a notice.
    answers: std::sync::Mutex<Vec<Vec<String>>>,
    /// How many times the password method was used.
    password_method: std::sync::atomic::AtomicUsize,
}

#[derive(Clone)]
struct FakeDevice {
    style: AuthStyle,
    hostname: String,
    /// How far through the keyboard-interactive exchange this connection is.
    step: Arc<std::sync::Mutex<u8>>,
    /// Whether the device is still answering a slow command: what is typed
    /// meanwhile is answered after it, as a device does.
    busy: Arc<tokio::sync::watch::Sender<bool>>,
    seen: Arc<Seen>,
}

impl server::Handler for FakeDevice {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Auth, Self::Error> {
        match self.style {
            // A device that takes no password method says so when asked
            // what it takes.
            AuthStyle::OtherWords | AuthStyle::PasscodeFirst | AuthStyle::NoticeAtLogin => {
                Ok(Auth::Reject {
                    proceed_with_methods: Some(MethodSet::from(
                        &[MethodKind::KeyboardInteractive][..],
                    )),
                    partial_success: false,
                })
            }
            _ => Ok(Auth::reject()),
        }
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.seen.users.lock().unwrap().push(user.to_string());
        self.seen
            .password_method
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match self.style {
            AuthStyle::PasswordOnly if password == "correct-horse" => Ok(Auth::Accept),
            // Refusing password auth is what pushes a real device's client on
            // to keyboard-interactive, where Duo lives.
            _ => Ok(Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..])),
                partial_success: false,
            }),
        }
    }

    async fn auth_keyboard_interactive(
        &mut self,
        user: &str,
        _submethods: &str,
        response: Option<server::Response<'_>>,
    ) -> Result<Auth, Self::Error> {
        self.seen.users.lock().unwrap().push(user.to_string());
        if self.style == AuthStyle::AlwaysReject {
            return Ok(Auth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            });
        }

        if matches!(
            self.style,
            AuthStyle::OtherWords
                | AuthStyle::PasscodeFirst
                | AuthStyle::OtherWordsAfterPassword
                | AuthStyle::NoticeAtLogin
        ) {
            let given: Option<Vec<String>> =
                response.map(|r| r.map(|b| String::from_utf8_lossy(&b).to_string()).collect());
            if let Some(given) = &given {
                self.seen.answers.lock().unwrap().push(given.clone());
            }
            let right = given.as_deref() == Some(&["correct-horse".to_string()][..]);
            let mut step = self.step.lock().unwrap();
            return Ok(match (self.style, given.is_some()) {
                (AuthStyle::OtherWords, _) if right => Auth::Accept,
                // Asked once more after an answer it does not take, and
                // refused after the next.
                (AuthStyle::OtherWords, answered) if !answered || *step == 0 => {
                    if answered {
                        *step = 1;
                    }
                    asks("Response: ", false)
                }
                (AuthStyle::PasscodeFirst, false) => asks("Passcode or option (1-1): ", false),
                (AuthStyle::OtherWordsAfterPassword, false) => asks("Response: ", false),
                (AuthStyle::NoticeAtLogin, false) => asks("Password: ", false),
                (AuthStyle::NoticeAtLogin, true) if *step == 0 && right => {
                    *step = 1;
                    asks(NOTICE, true)
                }
                (AuthStyle::NoticeAtLogin, true)
                    if *step == 1 && given.as_deref() == Some(&["yes".to_string()][..]) =>
                {
                    Auth::Accept
                }
                _ => Auth::Reject {
                    proceed_with_methods: None,
                    partial_success: false,
                },
            });
        }

        if self.style == AuthStyle::AsksAgain {
            let given = response
                .map(|r| {
                    r.map(|b| String::from_utf8_lossy(&b).to_string())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if given.iter().any(|a| !a.is_empty()) {
                self.seen
                    .passwords_given_again
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            return Ok(Auth::Partial {
                name: "Password".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            });
        }

        let mut step = self.step.lock().unwrap();
        match *step {
            0 => {
                *step = 1;
                Ok(Auth::Partial {
                    name: "Password".into(),
                    instructions: "".into(),
                    prompts: vec![("Password: ".into(), false)].into(),
                })
            }
            1 => {
                // Check what came back for the password prompt.
                let answered: Vec<String> = response
                    .map(|r| r.map(|b| String::from_utf8_lossy(&b).to_string()).collect())
                    .unwrap_or_default();
                if answered.first().map(String::as_str) != Some("correct-horse") {
                    return Ok(Auth::Reject {
                        proceed_with_methods: None,
                        partial_success: false,
                    });
                }
                *step = 2;
                // The Duo round: an instruction and nothing to type. A client
                // that insists on collecting an answer from a human stalls
                // here forever.
                Ok(Auth::Partial {
                    name: "Duo".into(),
                    instructions: "Duo two-factor login for admin".into(),
                    prompts: vec![].into(),
                })
            }
            _ => Ok(Auth::Accept),
        }
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cw: u32,
        _rh: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // The request asks for a reply, and a device sends one.
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        // A firewall that shows a notice after the login and holds the
        // session until it is accepted, by its name.
        if self.hostname.starts_with("FGT-BANNER") {
            session.data(
                channel,
                b"\r\nThis is a private system. Use is recorded.\r\n(Press 'a' to accept):"
                    .to_vec(),
            )?;
            return Ok(());
        }
        // A firewall whose management side is overloaded: the login is
        // taken and the prompt comes late.
        if self.hostname.starts_with("FW-BUSY") {
            let (handle, prompt) = (session.handle(), format!("\r\n{}#", self.hostname));
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let _ = handle.data(channel, prompt.into_bytes()).await;
            });
            return Ok(());
        }
        // A device draws its prompt as soon as the shell is up. That is the
        // only signal the client gets that login finished.
        session.data(channel, format!("\r\n{}#", self.hostname).into_bytes())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let line = String::from_utf8_lossy(data);
        let command = line.trim();

        if self.hostname.starts_with("FGT-BANNER") {
            let prompt = format!("{} # ", self.hostname);
            let mut accepted = self.step.lock().unwrap();
            if command == "a" {
                self.seen
                    .accepts_sent
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            let reply = match command {
                // The notice accepted: a new line, and then the prompt.
                "a" if *accepted == 0 => {
                    *accepted = 1;
                    format!("\r\n{prompt}")
                }
                // At the prompt, `a` is a command, and not one it knows.
                "a" => format!("a\r\nUnknown action 0\r\n{prompt}"),
                "get system status" => {
                    format!("{command}\r\nVersion: FortiGate-60F v7.4.1\r\n{prompt}")
                }
                other => format!("{other}\r\n{prompt}"),
            };
            session.data(channel, reply.into_bytes())?;
            return Ok(());
        }

        // Echo the command after the prompt, exactly as a real terminal does —
        // this is the case that broke extract_output before it was fixed.
        let body = match command {
            "terminal length 0" => String::new(),
            "show version" => {
                "Cisco IOS Software, Version 15.2(4)E7\r\nuptime is 3 weeks\r\n".into()
            }
            "show running-config" => {
                let mut c = String::from("Building configuration...\r\n\r\n");
                c.push_str("Current configuration : 1234 bytes\r\n!\r\nversion 15.2\r\n!\r\n");
                c.push_str(&format!("hostname {}\r\n!\r\n", self.hostname));
                for i in 1..=4 {
                    c.push_str(&format!(
                        "interface GigabitEthernet0/{i}\r\n switchport mode access\r\n!\r\n"
                    ));
                }
                // A banner containing a bare '#', which is the thing that used
                // to truncate a capture by looking like a prompt.
                c.push_str("banner motd #\r\nUnauthorized access prohibited\r\n#\r\n!\r\nend\r\n");
                c
            }
            // A device that streams and never draws a prompt — a
            // `terminal monitor` left on, a log that never pages. Sent in
            // chunks the way a real channel delivers it, with no prompt at the
            // end of any of them.
            "show log" => {
                session.data(channel, format!("{command}\r\n").into_bytes())?;
                let line =
                    "%SYS-5-CONFIG_I: Configured from console by admin on vty0 (192.0.2.10)\r\n";
                let chunk = line.repeat(64).into_bytes();
                for _ in 0..64 {
                    session.data(channel, chunk.clone())?;
                }
                return Ok(());
            }
            // A traceroute whose later hops are silent — three hops
            // printed, then nothing and no prompt before the client gives up.
            "traceroute 198.51.100.9" => {
                session.data(channel, format!("{command}\r\nType escape sequence to abort.\r\nTracing the route to 198.51.100.9\r\n").into_bytes())?;
                session.data(channel, b"  1 192.0.2.1 1 msec 0 msec 1 msec\r\n".to_vec())?;
                session.data(
                    channel,
                    b"  2 203.0.113.1 12 msec 10 msec 11 msec\r\n".to_vec(),
                )?;
                session.data(channel, b"  3  *  *  * \r\n".to_vec())?;
                return Ok(());
            }
            // A configuration that arrives in two pieces, the first ending
            // on a line that reads like a prompt: the close of a comment in
            // a page of markup the device keeps, a word and a hash. The
            // rest, and the real prompt, follow a moment later, as the next
            // packet does.
            "show full-configuration" | "show configuration" => {
                let ending = if command == "show full-configuration" {
                    "-->"
                } else {
                    "Building-2#"
                };
                let first = format!("{command}\r\nconfig system replacemsg\r\n    set buffer \"<html>\r\n<!-- shown when a page is blocked\r\n{ending}\r\n");
                session.data(channel, first.into_bytes())?;
                let handle = session.handle();
                let rest = format!("</html>\"\r\nend\r\nconfig system interface\r\n    edit \"port1\"\r\n    next\r\nend\r\n{}#", self.hostname);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let _ = handle.data(channel, rest.into_bytes()).await;
                });
                return Ok(());
            }
            // A command that takes longer than the session will wait: its
            // answer and the prompt after it arrive only once the test says
            // so, after the session has given up on it.
            "show slow" => {
                session.data(channel, format!("{command}\r\n").into_bytes())?;
                self.busy.send_replace(true);
                let handle = session.handle();
                let rest = format!(
                    "the slow answer, line 1\r\nthe slow answer, line 2\r\n{}#",
                    self.hostname
                );
                let (seen, busy) = (Arc::clone(&self.seen), Arc::clone(&self.busy));
                tokio::spawn(async move {
                    seen.finish_slow.notified().await;
                    let _ = handle.data(channel, rest.into_bytes()).await;
                    busy.send_replace(false);
                });
                return Ok(());
            }
            // An answer in two packets, cut inside a character: the first
            // ends on the first byte of a two-byte letter, the second
            // begins with the other.
            "show interfaces description" => {
                let mut first = format!("{command}\r\nGi0/1  up  up  B").into_bytes();
                first.push(0xC3);
                session.data(channel, first)?;
                let mut rest = vec![0xBC];
                rest.extend_from_slice(format!("ro 3.OG\r\n{}#", self.hostname).as_bytes());
                let handle = session.handle();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let _ = handle.data(channel, rest).await;
                });
                return Ok(());
            }
            // A session the device ends part-way through an answer: the
            // first lines, then the channel closed and no prompt.
            "show startup-config" => {
                let mut c = format!(
                    "{command}\r\n!\r\nversion 15.2\r\n!\r\nhostname {}\r\n!\r\n",
                    self.hostname
                );
                for i in 1..=3 {
                    c.push_str(&format!(
                        "interface GigabitEthernet0/{i}\r\n switchport mode access\r\n!\r\n"
                    ));
                }
                session.data(channel, c.into_bytes())?;
                let handle = session.handle();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let _ = handle.eof(channel).await;
                    let _ = handle.close(channel).await;
                });
                return Ok(());
            }
            _ => "% Invalid input detected at '^' marker.\r\n".into(),
        };

        let answer = format!("{command}\r\n{body}{}#", self.hostname).into_bytes();
        // One command at a time: while a slow one is being answered, the
        // next waits its turn.
        if *self.busy.borrow() {
            let handle = session.handle();
            let mut busy = self.busy.subscribe();
            tokio::spawn(async move {
                let _ = busy.wait_for(|b| !*b).await;
                let _ = handle.data(channel, answer).await;
            });
            return Ok(());
        }
        session.data(channel, answer)?;
        Ok(())
    }
}

/// Starts a fake device on a random port and returns its address.
async fn start_device(style: AuthStyle, hostname: &str) -> String {
    start_device_seen(style, hostname).await.0
}

/// [`start_device`], with what the device sees.
async fn start_device_seen(style: AuthStyle, hostname: &str) -> (String, Arc<Seen>) {
    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
        .expect("generate host key");
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = FakeDevice {
        style,
        hostname: hostname.to_string(),
        step: Arc::new(std::sync::Mutex::new(0)),
        busy: Arc::new(tokio::sync::watch::channel(false).0),
        seen: Arc::new(Seen::default()),
    };
    let seen = Arc::clone(&handler.seen);

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let config = Arc::clone(&config);
            // A fresh handler per connection, so the keyboard-interactive step
            // counter does not leak between tests.
            let handler = FakeDevice {
                step: Arc::new(std::sync::Mutex::new(0)),
                busy: Arc::new(tokio::sync::watch::channel(false).0),
                ..handler.clone()
            };
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, handler).await;
            });
        }
    });

    (addr.to_string(), seen)
}

fn creds(password: &str) -> Credentials {
    Credentials {
        username: "admin".into(),
        password: Secret::new(password),
        enable_password: None,
    }
}

fn options(port: u16) -> SshOptions {
    SshOptions {
        port,
        connect_timeout: Duration::from_secs(10),
        silent_wait: corelens_discover::ssh::SIGN_IN_WAIT,
        prompt_wait: None,
        auth_timeout: Duration::from_secs(20),
        command_timeout: Duration::from_secs(10),
        login_transcript: None,
        support_capture: None,
        refuse_windows: false,
        max_output_bytes: corelens_discover::ssh::DEFAULT_MAX_OUTPUT_BYTES,
    }
}

fn port_of(addr: &str) -> u16 {
    addr.rsplit(':').next().unwrap().parse().unwrap()
}

#[tokio::test]
async fn connects_authenticates_and_runs_a_command() {
    let addr = start_device(AuthStyle::PasswordOnly, "CORE-SW-01").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));

    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .expect("should connect and log in");

    assert_eq!(
        device.hostname(),
        "CORE-SW-01",
        "the prompt names the device"
    );

    let out = device.run("show version").await.unwrap();
    assert!(out.contains("Cisco IOS Software"), "got: {out:?}");
    assert!(!out.contains("show version"), "the echo leaked: {out:?}");
    assert!(!out.contains("CORE-SW-01#"), "the prompt leaked: {out:?}");

    device.close().await;
}

/// A command's output is bounded in bytes, not only in seconds.
///
/// Before the ceiling this waited out the whole `command_timeout` while the
/// buffer grew and the screen was rendered on every chunk, and then reported
/// a timeout — which says nothing about what the device was doing.
#[tokio::test]
async fn a_command_that_streams_without_a_prompt_is_abandoned_at_the_ceiling() {
    let addr = start_device(AuthStyle::PasswordOnly, "LAB-SW2").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut options = options(port_of(&addr));
    // Far below the default, so the test says something about the rule and
    // not about how fast loopback is. The device sends about 300 KB.
    options.max_output_bytes = 64 * 1024;
    // Long enough that only the ceiling can end the wait.
    options.command_timeout = Duration::from_secs(20);

    let mut device = Device::connect("127.0.0.1", &creds("correct-horse"), options, store, None)
        .await
        .expect("connect");
    let started = std::time::Instant::now();
    let error = match device.run("show log").await {
        Ok(out) => panic!(
            "it never prompts, so this cannot succeed; got {} bytes",
            out.len()
        ),
        Err(e) => e,
    };
    assert!(
        matches!(error, SshError::OutputTooLarge { limit: 65_536, .. }),
        "the ceiling, not the timeout: {error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it did not wait for the timeout"
    );
    let said = error.to_string();
    assert!(
        said.contains("show log") && said.contains("abandoned"),
        "{said}"
    );
    assert!(!said.contains("CONFIG_I"), "no output in the error");
}

#[tokio::test]
async fn a_duo_push_completes_without_anything_to_type() {
    // The case this whole design exists for: the device refuses password auth,
    // asks for the password over keyboard-interactive, then sends a round with
    // no prompts while a push is outstanding. A client that waits for a human
    // to type something stalls here forever.
    let addr = start_device(AuthStyle::DuoPush, "EDGE-RTR").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(32);

    let device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        Some(tx),
    )
    .await
    .expect("a push-only Duo exchange should complete on its own");

    assert_eq!(device.hostname(), "EDGE-RTR");

    // And the user was told to look at their phone — without this a push is
    // indistinguishable from a hang.
    let mut told = None;
    while let Ok(p) = rx.try_recv() {
        if let SshProgress::AwaitingSecondFactor { message, .. } = p {
            told = Some(message);
        }
    }
    let message = told.expect("the UI must be told a second factor is pending");
    assert!(message.contains("Duo two-factor login"), "got: {message}");
    assert!(message.contains("phone"), "got: {message}");

    device.close().await;
}

#[tokio::test]
async fn a_configuration_survives_a_banner_containing_a_hash() {
    // A '#' inside a banner looks exactly like a prompt. Getting this wrong
    // truncates the capture and nobody notices until a restore.
    let addr = start_device(AuthStyle::PasswordOnly, "CORE-SW-01").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .unwrap();

    let config = device.run("show running-config").await.unwrap();

    assert!(config.contains("hostname CORE-SW-01"));
    assert!(
        config.contains("interface GigabitEthernet0/4"),
        "capture stopped early: {config:?}"
    );
    assert!(
        config.trim().ends_with("end"),
        "capture did not reach the end: {config:?}"
    );
    assert!(corelens_discover::cli::looks_like_config(&config).is_ok());

    device.close().await;
}

#[tokio::test]
async fn a_configuration_is_read_past_a_line_that_only_looks_like_a_prompt() {
    // The device's packets end where they end. One that ends on a line of
    // the configuration which reads like a prompt is not the end of the
    // answer: the rest is on its way.
    let addr = start_device(AuthStyle::PasswordOnly, "EDGE-FW-01").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .unwrap();

    for command in ["show full-configuration", "show configuration"] {
        let config = device.run(command).await.unwrap();
        assert!(
            config.contains("config system interface"),
            "`{command}` stopped early: {config:?}"
        );
        assert!(
            config.trim().ends_with("end"),
            "`{command}` did not reach the end: {config:?}"
        );
        // The next command starts clean: nothing of this one is left to
        // arrive in front of its answer.
        let version = device.run("show version").await.unwrap();
        assert!(
            version.starts_with("Cisco IOS Software"),
            "after `{command}`: {version:?}"
        );
    }

    device.close().await;
}

#[tokio::test]
async fn a_session_that_closes_part_way_through_an_answer_is_not_an_answer() {
    // What arrived before the device hung up is not the configuration, and
    // must never come back as one to be filed.
    let addr = start_device(AuthStyle::PasswordOnly, "CORE-SW-01").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .unwrap();

    let result = device.run("show startup-config").await;
    assert!(
        result.is_err(),
        "a part of an answer came back as the whole: {result:?}"
    );
    let said = result.unwrap_err().to_string();
    assert!(said.contains("show startup-config"), "{said}");
    // What did arrive is still there to be looked at.
    assert!(device
        .take_partial("show startup-config")
        .contains("interface GigabitEthernet0/3"));

    device.close().await;
}

#[tokio::test]
async fn wrong_credentials_are_reported_as_such() {
    let addr = start_device(AuthStyle::AlwaysReject, "SW1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));

    let err = match Device::connect(
        "127.0.0.1",
        &creds("wrong"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("bad credentials must not connect"),
    };

    // Whoever reads this needs to know it was the credentials, not the network.
    let msg = err.to_string();
    assert!(
        matches!(err, SshError::AuthFailed { .. }) || msg.contains("rejected"),
        "unhelpful error: {msg}"
    );
    assert!(
        !msg.contains("wrong"),
        "the attempted password leaked into the error: {msg}"
    );
}

/// A letter outside ASCII is several bytes, and a packet can end between
/// them. Each packet turned into text by itself made two broken characters
/// of the letter, in a different place each time the device cut its packets
/// differently: two backups of one configuration that did not match.
#[tokio::test]
async fn a_character_cut_across_two_packets_is_read_whole() {
    let addr = start_device(AuthStyle::PasswordOnly, "SW1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .unwrap();
    let out = device.run("show interfaces description").await.unwrap();
    assert!(out.contains("Büro 3.OG"), "{out:?}");
    assert!(!out.contains('\u{fffd}'), "{out:?}");
    device.close().await;
}

/// A command given up on is still being answered by the device. The next
/// command was sent at once and read the rest of the old answer as its
/// own: one command's output filed under another's name, and every answer
/// after it one behind.
#[tokio::test]
async fn the_answer_to_a_command_given_up_on_is_not_the_next_commands() {
    let (addr, seen) = start_device_seen(AuthStyle::PasswordOnly, "SW1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .unwrap();
    // The device does not answer until it is told to, so this is given up on
    // at its second whatever the machine's speed.
    let slow = device.run_within("show slow", Duration::from_secs(1)).await;
    assert!(
        matches!(slow, Err(SshError::CommandTimeout { .. })),
        "{slow:?}"
    );
    // The device finishes the slow answer while the next command is on its way.
    seen.finish_slow.notify_one();
    let next = device
        .run("show version")
        .await
        .expect("the session is in step again once the old answer has ended");
    assert!(
        next.starts_with("Cisco IOS Software"),
        "the answer is the command's own: {next:?}"
    );
    assert!(!next.contains("slow answer"), "{next:?}");
    let after = device.run("show version").await.unwrap();
    assert!(after.starts_with("Cisco IOS Software"), "{after:?}");
    device.close().await;
}

/// And where the old answer does not end, the next command is not sent
/// into the middle of it: it fails, and says that is why.
#[tokio::test]
async fn a_command_is_not_sent_while_an_earlier_one_is_still_unanswered() {
    let addr = start_device(AuthStyle::PasswordOnly, "SW1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut wait_a_second = options(port_of(&addr));
    wait_a_second.command_timeout = Duration::from_secs(1);
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        wait_a_second,
        store,
        None,
    )
    .await
    .unwrap();
    // Three hops and then silence, with no prompt after them.
    let first = device.run("traceroute 198.51.100.9").await;
    assert!(
        matches!(first, Err(SshError::CommandTimeout { .. })),
        "{first:?}"
    );
    let next = device.run("show version").await;
    assert!(
        matches!(next, Err(SshError::StillAnswering { .. })),
        "{next:?}"
    );
    assert!(next
        .unwrap_err()
        .to_string()
        .contains("`show version` was not sent"));
    device.close().await;
}

/// A notice to accept is accepted once. It was looked for anywhere in what
/// had arrived and remembered by the line it was last on, so the prompt
/// drawn on the next line had it accepted again: a stray `a` at the
/// firewall's prompt, and every answer after it one command behind.
#[tokio::test]
async fn a_notice_to_accept_is_accepted_once() {
    let (addr, seen) = start_device_seen(AuthStyle::PasswordOnly, "FGT-BANNER").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .unwrap();
    let out = device.run("get system status").await.unwrap();
    assert_eq!(
        seen.accepts_sent.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "`a` is sent for the notice and not again"
    );
    assert!(
        out.contains("FortiGate-60F") && !out.contains("Unknown action"),
        "the command has its own answer: {out:?}"
    );
    device.close().await;
}

/// A password asked for a second time in one exchange has been refused.
/// Given again at every ask, one stale login was eight failed attempts on
/// one device, and an account that locks after three was locked.
#[tokio::test]
async fn a_password_asked_for_again_is_not_given_again() {
    let (addr, seen) = start_device_seen(AuthStyle::AsksAgain, "SW1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let err = match Device::connect(
        "127.0.0.1",
        &creds("stale-not-a-password"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("a refused password must not connect"),
    };
    assert!(matches!(err, SshError::AuthFailed { .. }), "{err}");
    assert_eq!(
        seen.passwords_given_again
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the password is given to the first ask and to no other"
    );
}

#[tokio::test]
async fn a_host_key_is_remembered_and_a_change_is_refused() {
    let addr = start_device(AuthStyle::PasswordOnly, "SW1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));

    Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        Arc::clone(&store),
        None,
    )
    .await
    .unwrap()
    .close()
    .await;

    assert_eq!(
        store.lock().unwrap().len(),
        1,
        "first contact should record the key"
    );

    // A second device on a new port has a different key. Pretend it is the
    // same host by rewriting the stored fingerprint to something else, which
    // is what an intercepted connection would look like.
    let addr2 = start_device(AuthStyle::PasswordOnly, "SW1").await;
    let port2 = port_of(&addr2);
    store
        .lock()
        .unwrap()
        .remember("127.0.0.1", port2, "SHA256:definitely-not-the-real-key");

    let err = match Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port2),
        Arc::clone(&store),
        None,
    )
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("a changed host key must refuse to connect"),
    };

    assert!(matches!(err, SshError::HostKeyChanged(_)), "got: {err}");
    let msg = err.to_string();
    assert!(
        msg.contains("clear"),
        "the message must point at the way out: {msg}"
    );
}

/// A small firewall in FIPS mode takes the connection at once and then half
/// a minute over its banner and the key exchange: the time for a connection
/// is not the time for that.
#[tokio::test]
async fn a_device_slow_over_the_key_exchange_is_waited_for() {
    let addr = start_device(AuthStyle::PasswordOnly, "FW-1").await;
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = door.local_addr().unwrap().port();
    tokio::spawn(async move {
        // Its banner comes late, and what it is asked reaches it later.
        let (from, _) = door.accept().await.unwrap();
        let to = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (mut asked, mut answered) = from.into_split();
        let (mut says, mut hears) = to.into_split();
        let back = async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            tokio::io::copy(&mut says, &mut answered).await
        };
        let there = async {
            tokio::time::sleep(Duration::from_secs(4)).await;
            tokio::io::copy(&mut asked, &mut hears).await
        };
        let _ = tokio::join!(back, there);
    });
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut opts = options(port);
    opts.connect_timeout = Duration::from_secs(1);
    let device = Device::connect("127.0.0.1", &creds("correct-horse"), opts, store, None)
        .await
        .expect("it answers, only late");
    assert_eq!(device.hostname(), "FW-1");
    device.close().await;
}

/// The first prompt has a time of its own where a caller gives it one: an
/// overloaded firewall takes the login and draws it a minute and more later,
/// while a command is still given up on sooner.
#[tokio::test]
async fn a_first_prompt_that_comes_late_is_waited_for_where_asked() {
    let connect = |prompt_wait: Option<Duration>| async move {
        let addr = start_device(AuthStyle::PasswordOnly, "FW-BUSY").await;
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let mut opts = options(port_of(&addr));
        opts.command_timeout = Duration::from_secs(1);
        opts.prompt_wait = prompt_wait;
        Device::connect("127.0.0.1", &creds("correct-horse"), opts, store, None).await
    };
    let Err(e) = connect(None).await else {
        panic!("a command's time is too short for it");
    };
    assert!(e.timed_out_logging_in(), "{e}");
    let device = connect(Some(Duration::from_secs(20)))
        .await
        .expect("its prompt comes");
    assert_eq!(device.hostname(), "FW-BUSY");
    device.close().await;
}

#[tokio::test]
async fn an_unreachable_device_fails_fast_rather_than_waiting_for_a_push() {
    // The connect deadline is short on purpose: a crawl must keep moving past
    // dead addresses, and only *authentication* waits on a human.
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    // Bound and never listening: refused at once, and no other program can
    // be listening there while this runs.
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let opts = SshOptions {
        port: held.local_addr().unwrap().port(),
        connect_timeout: Duration::from_secs(3),
        silent_wait: corelens_discover::ssh::SIGN_IN_WAIT,
        prompt_wait: None,
        auth_timeout: Duration::from_secs(60),
        command_timeout: Duration::from_secs(10),
        login_transcript: None,
        support_capture: None,
        refuse_windows: false,
        max_output_bytes: corelens_discover::ssh::DEFAULT_MAX_OUTPUT_BYTES,
    };

    let started = std::time::Instant::now();
    let err = match Device::connect("127.0.0.1", &creds("x"), opts, store, None).await {
        Err(e) => e,
        Ok(_) => panic!("nothing is listening there"),
    };
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_secs(10),
        "took {elapsed:?}; a dead device must not wait out the auth deadline"
    );
    assert!(err.to_string().contains("127.0.0.1"), "got: {err}");
}

// ---------------------------------------------------------------------------
// A device that paints a screen instead of printing lines.
//
// This is the Aruba 2930M, reconstructed from the bytes it actually sent over
// four failed rounds. Nothing here is invented: the banner held on a keypress
// is one fix, the `\r` it wants rather than `\n` is another, and the
// `ESC[1920;1920H ESC[6n` terminal measurement it will not move past is
// The fourth thing — the one none of those fixed — is that when it
// finally draws its prompt it wraps it in erase sequences, so read as a raw
// stream the buffer ends in the `K` of `ESC[K` and there is no prompt to find.
//
// A device that does all four is the only honest test of the claim that this
// is fixed, because fixing any three of them still leaves a crawl that hangs.

/// How far through the painted login this connection has got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// The banner is on screen, waiting for a keypress.
    Banner,
    /// The screen has been repainted and the terminal measured; the device is
    /// waiting to be told where the cursor is.
    Measuring,
    /// Logged in, drawing prompts.
    Ready,
}

#[derive(Clone)]
struct PaintingDevice {
    hostname: String,
    phase: Arc<std::sync::Mutex<Phase>>,
    /// Set when the device is never going to draw a prompt at all, which is
    /// what a crawl has to be able to report on rather than merely survive.
    never_prompts: bool,
}

impl PaintingDevice {
    /// The prompt as this device draws it: clear the line, write it, then
    /// erase to the end. The trailing erase is what defeated `find_prompt`.
    fn prompt(&self) -> String {
        format!("\x1b[2K{}#\x1b[K", self.hostname)
    }
}

impl server::Handler for PaintingDevice {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
        if password == "correct-horse" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            })
        }
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cw: u32,
        _rh: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // The request asks for a reply, and a device sends one.
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        // The copyright notice and the restricted-rights legend, then a
        // keypress it will wait on indefinitely.
        session.data(
            channel,
            concat!(
                "\r\nGathering information, please wait...\r\n",
                "\r\nRESTRICTED RIGHTS LEGEND\r\n",
                "\r\nPress any key to continue",
            )
            .to_string()
            .into_bytes(),
        )?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let phase = *self.phase.lock().unwrap();
        match phase {
            Phase::Banner => {
                // A line feed is not what the Enter key sends, and this device
                // knows the difference.
                if !data.contains(&b'\r') {
                    return Ok(());
                }
                if self.never_prompts {
                    // It answers, and then simply stops — the case a crawl has
                    // to be able to explain rather than merely time out on.
                    return Ok(());
                }
                *self.phase.lock().unwrap() = Phase::Measuring;
                // Reset the screen, then drive the cursor off the end and ask
                // where it landed. Nothing more is sent until it is told.
                session.data(
                    channel,
                    concat!(
                        "\x1b[13;1H\x1b[?25h\x1b[200;27H\x1b[?6l\x1b[1;200r\x1b[?7h",
                        "\x1b[2J\x1b[1;1H",
                        "\x1b[1920;1920H\x1b[6n",
                    )
                    .to_string()
                    .into_bytes(),
                )?;
            }
            Phase::Measuring => {
                // Only a cursor-position report moves it on.
                let said = String::from_utf8_lossy(data);
                if !(said.starts_with("\x1b[") && said.ends_with('R')) {
                    return Ok(());
                }
                *self.phase.lock().unwrap() = Phase::Ready;
                // The whole screen, in one go, with no newline anywhere in
                // it: the notice at the top, a hint pinned to the bottom, and
                // only then the prompt, drawn back up at row 3.
                //
                // **This is the part no stream reader can survive.** Read as
                // text there is one enormous line, and its last characters
                // are the prompt with the bottom-of-screen hint run into the
                // front of it — so whatever is judged, it is not a hostname.
                // Rendered, the prompt is alone on row 3 with the cursor
                // sitting after it.
                session.data(
                    channel,
                    format!(
                        "\x1b[2J\x1b[1;1HYour previous successful login was on 2026-09-21\
                         \x1b[24;1H\x1b[2KUse 'menu' for the menu interface\
                         \x1b[3;1H{}",
                        self.prompt()
                    )
                    .into_bytes(),
                )?;
            }
            Phase::Ready => {
                let line = String::from_utf8_lossy(data);
                let command = line.trim();
                let body = match command {
                    "terminal length 0" | "no page" => String::new(),
                    "show version" => {
                        "Image stamp: /ws/swbuildm/rel_WC_16_10\r\nSoftware revision: WC.16.10.0009\r\n".into()
                    }
                    _ => "Invalid input: ".to_string() + command + "\r\n",
                };
                session.data(
                    channel,
                    format!("{command}\r\n{body}{}", self.prompt()).into_bytes(),
                )?;
            }
        }
        Ok(())
    }
}

async fn start_painting_device(hostname: &str, never_prompts: bool) -> String {
    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
        .expect("generate host key");
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hostname = hostname.to_string();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let config = Arc::clone(&config);
            let handler = PaintingDevice {
                hostname: hostname.clone(),
                phase: Arc::new(std::sync::Mutex::new(Phase::Banner)),
                never_prompts,
            };
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, handler).await;
            });
        }
    });
    addr.to_string()
}

#[tokio::test]
async fn a_device_that_paints_its_screen_reaches_a_prompt() {
    // Four rounds of one-fix-at-a-time on a production switch, and this is
    // the shape of all four at once. Without the fix this hangs until the
    // command timeout, every time, on a prompt that arrived immediately.
    let addr = start_painting_device("LAB-SW9", false).await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));

    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .expect("a painted prompt is still a prompt");

    assert_eq!(device.hostname(), "LAB-SW9", "read off the rendered screen");

    let out = device.run("show version").await.expect("run a command");
    assert!(out.contains("WC.16.10.0009"), "got: {out:?}");
    assert!(!out.contains("LAB-SW9#"), "the prompt leaked: {out:?}");

    device.close().await;
}

#[tokio::test]
async fn a_device_that_never_prompts_leaves_what_it_sent() {
    // The crawl cannot be fixed by guessing, and for four rounds
    // guessing was all there was, because nothing kept what the device said.
    let addr = start_painting_device("LAB-SW9", true).await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let kept: Arc<std::sync::Mutex<Vec<u8>>> = Arc::default();

    let mut options = options(port_of(&addr));
    options.command_timeout = Duration::from_secs(2);
    options.login_transcript = Some(Arc::clone(&kept));

    let error =
        match Device::connect("127.0.0.1", &creds("correct-horse"), options, store, None).await {
            Ok(_) => panic!("it never draws a prompt, so connecting must not succeed"),
            Err(e) => e,
        };
    assert!(
        matches!(error, SshError::CommandTimeout { .. }),
        "got: {error:?}"
    );
    // Said as what happened: the login was taken and no prompt came. No
    // command was running, and none is named.
    assert!(error.timed_out_logging_in(), "got: {error:?}");
    let words = error.to_string();
    assert!(
        words.starts_with("127.0.0.1 took the login and showed no command prompt in time"),
        "got: {words}"
    );
    assert!(
        !words.contains("while running") && !words.contains("<login>"),
        "got: {words}"
    );

    let said = kept.lock().unwrap().clone();
    let readable = corelens_discover::cli::escape_for_reading(&said);
    assert!(
        readable.contains("RESTRICTED RIGHTS LEGEND"),
        "got: {readable}"
    );
    assert!(
        readable.contains("Press any key to continue"),
        "got: {readable}"
    );
    // And it is safe to paste: no raw escape survived the rendering.
    assert!(!readable.contains('\x1b'), "a raw escape got through");
}

/// Enforced against the real code rather than against
/// hand-written log lines.
///
/// A whole session runs with the debug log on — connect, authenticate, take a
/// shell, find a prompt, run commands — and the assertion is that the password
/// it authenticated with is nowhere in the file. A debug log is the most
/// natural place in a program for a secret to end up, because the instinct
/// that produces one is "print everything and look at it later"; and it is the
/// file most likely to be attached to a message and sent on, because that is
/// what it is for.
#[tokio::test]
async fn a_real_session_writes_a_useful_log_and_leaks_no_password() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("crawl.log");
    corelens_discover::debuglog::start(&path, "Corelens test").expect("start the log");

    let addr = start_device(AuthStyle::PasswordOnly, "CORE-SW-02").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .expect("connect");
    let _ = device.run("show version").await.expect("run");
    let _ = device.run("show running-config").await.expect("run");
    device.close().await;

    corelens_discover::debuglog::stop();
    let log = std::fs::read_to_string(&path).expect("the log is there");

    // It says what happened, in order.
    // That it connected, and nothing of whom as: a user name is half of
    // a login, and this file is made to be sent on.
    assert!(
        log.contains(&format!("127.0.0.1:{} connecting", port_of(&addr))),
        "the connection is recorded:\n{log}"
    );
    assert!(
        !log.lines()
            .any(|l| l.contains("connecting") && l.contains("admin")),
        "the login's user name is not:\n{log}"
    );
    assert!(
        log.contains("authenticated"),
        "the outcome is recorded:\n{log}"
    );
    assert!(
        log.contains("CORE-SW-02#"),
        "the prompt is recorded:\n{log}"
    );
    assert!(
        log.contains("ran `show version`"),
        "the command is named:\n{log}"
    );
    assert!(
        log.contains("ran `show running-config`"),
        "and so is this one:\n{log}"
    );
    assert!(log.contains(" bytes, "), "the output is counted:\n{log}");

    // And it says nothing it should not.
    assert!(
        !log.contains("correct-horse"),
        "the password reached the log:\n{log}"
    );
    assert!(
        !log.contains("switchport mode access"),
        "the running-config reached the log:\n{log}",
    );
    assert!(
        !log.contains("Unauthorized access prohibited"),
        "the banner reached the log:\n{log}",
    );
}

/// A command's output is seen while it runs, and what arrived before
/// a timeout is kept — a traceroute's hops so far, not nothing.
#[tokio::test]
async fn output_is_watched_as_it_arrives_and_kept_when_the_command_times_out() {
    let addr = start_device(AuthStyle::PasswordOnly, "CORE-SW-01").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut options = options(port_of(&addr));
    options.command_timeout = Duration::from_secs(2);
    let mut device = Device::connect("127.0.0.1", &creds("correct-horse"), options, store, None)
        .await
        .expect("connect");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    device.watch(Some(tx));
    let err = device
        .run("traceroute 198.51.100.9")
        .await
        .expect_err("the trace never finishes");
    assert!(
        matches!(err, corelens_discover::ssh::SshError::CommandTimeout { .. }),
        "{err}"
    );
    let mut seen = String::new();
    while let Ok(chunk) = rx.try_recv() {
        seen.push_str(&chunk);
    }
    assert!(seen.contains("203.0.113.1"), "watched: {seen:?}");
    let partial = device.take_partial("traceroute 198.51.100.9");
    let hops = corelens_discover::trace::parse_traceroute(&partial);
    assert_eq!(hops.len(), 3, "{partial:?}");
    assert_eq!(hops[1].address.as_deref(), Some("203.0.113.1"));
    assert!(
        !partial.contains("traceroute 198.51.100.9"),
        "the echo is removed: {partial:?}"
    );
}

/// A device that refuses one saved login is tried with the next, and the
/// caller learns which one it took.
#[tokio::test]
async fn the_next_saved_login_is_tried_when_one_is_refused() {
    let addr = start_device(AuthStyle::PasswordOnly, "ACCESS-SW-07").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let logins = [
        creds("not-this-one"),
        creds("nor-this-one"),
        creds("correct-horse"),
    ];

    let (device, taken) = corelens_discover::ssh::connect_first_accepted(
        "127.0.0.1",
        &logins,
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .expect("the third login is accepted");

    assert_eq!(taken, 2);
    assert_eq!(device.hostname(), "ACCESS-SW-07");
    device.close().await;
}

/// Every login refused is reported as a refusal, not as a network fault.
#[tokio::test]
async fn every_login_refused_is_reported_as_refused() {
    let addr = start_device(AuthStyle::AlwaysReject, "SW1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let logins = [creds("one-fake"), creds("two-fake")];

    let err = match corelens_discover::ssh::connect_first_accepted(
        "127.0.0.1",
        &logins,
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("no login should be accepted"),
    };
    assert!(matches!(err, SshError::AuthFailed { .. }), "got: {err}");
}

/// A device nobody can reach is not tried once per login: the first
/// failure that is not a refusal ends it.
#[tokio::test]
async fn an_unreachable_device_is_not_retried_per_login() {
    // Bound and never listening: the port stays this test's while it
    // runs, so no other test's server can take it, and a connection to
    // it is refused.
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = held.local_addr().unwrap().port();
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let logins = [creds("one-fake"), creds("two-fake"), creds("three-fake")];
    let (tx, mut rx) = mpsc::channel(32);

    let err = match corelens_discover::ssh::connect_first_accepted(
        "127.0.0.1",
        &logins,
        options(port),
        store,
        Some(tx),
    )
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("nothing listens there"),
    };
    assert!(
        !matches!(err, SshError::AuthFailed { .. }),
        "a network fault, not a refusal: {err}"
    );
    let mut connecting = 0;
    while let Ok(p) = rx.try_recv() {
        if matches!(p, SshProgress::Connecting { .. }) {
            connecting += 1;
        }
    }
    assert_eq!(connecting, 1, "one attempt, not one per login");
}

/// One device asked what it is over a real session: the name comes off its
/// prompt, the family off its version, and nothing sent is a question about
/// another device.
#[tokio::test]
async fn a_device_is_asked_what_it_is_and_nothing_else() {
    let addr = start_device(AuthStyle::PasswordOnly, "CORE-SW-01").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .expect("should connect and log in");

    let info = corelens_discover::deviceinfo::read(&mut device, "127.0.0.1").await;
    device.close().await;

    assert_eq!(info.hostname, "CORE-SW-01");
    // The release alone, as a crawl writes it, and no model where the
    // version text names none: never the text's first line for either.
    assert_eq!(info.software.as_deref(), Some("15.2(4)E7"), "{info:?}");
    assert_eq!(info.model, None, "{info:?}");
    assert_eq!(
        info.commands.first().map(String::as_str),
        Some("show version")
    );
    for c in &info.commands {
        let l = c.to_ascii_lowercase();
        for word in ["cdp", "lldp", "neighbor", "arp", "mac address", "route"] {
            assert!(!l.contains(word), "`{c}` was sent");
        }
    }
}

// ------------------------------------------- a login typed for one session

/// A login typed in the terminal's form: one `Credentials`, offered alone.
fn typed_login(password: &str) -> Credentials {
    Credentials {
        username: "typed-user".into(),
        password: Secret::new(password),
        enable_password: None,
    }
}

/// What the shell shows until `want` is on the screen.
async fn screen_until(shell: &mut Shell, want: &str) -> String {
    let mut screen = String::new();
    while !screen.contains(want) {
        let more = tokio::time::timeout(Duration::from_secs(10), shell.read())
            .await
            .expect("the device went quiet")
            .expect("the device hung up");
        screen.push_str(&String::from_utf8_lossy(&more));
    }
    screen
}

/// The user names the device was offered, once each.
fn users_offered(seen: &Seen) -> Vec<String> {
    let mut users = seen.users.lock().unwrap().clone();
    users.dedup();
    users
}

#[tokio::test]
async fn a_typed_login_opens_a_shell_over_the_password_method() {
    let (addr, seen) = start_device_seen(AuthStyle::PasswordOnly, "SW-TYPED").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (mut shell, taken) = open_shell_first_accepted(
        "127.0.0.1",
        &[typed_login("correct-horse")],
        options(port_of(&addr)),
        store,
        120,
        30,
        None,
    )
    .await
    .expect("the typed login should open a shell");
    assert_eq!(taken, 0);
    screen_until(&mut shell, "SW-TYPED#").await;
    shell.close().await;
    assert_eq!(users_offered(&seen), ["typed-user"]);
}

#[tokio::test]
async fn a_typed_login_opens_a_shell_over_keyboard_interactive() {
    let (addr, seen) = start_device_seen(AuthStyle::DuoPush, "SW-PUSH").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (mut shell, taken) = open_shell_first_accepted(
        "127.0.0.1",
        &[typed_login("correct-horse")],
        options(port_of(&addr)),
        store,
        120,
        30,
        None,
    )
    .await
    .expect("the typed login should open a shell after the push");
    assert_eq!(taken, 0);
    screen_until(&mut shell, "SW-PUSH#").await;
    shell.close().await;
    assert_eq!(users_offered(&seen), ["typed-user"]);
}

/// A typed login the device refuses is offered once: nothing else is tried
/// after it, and a password asked for again is not given again.
#[tokio::test]
async fn a_refused_typed_login_is_offered_once() {
    let (addr, seen) = start_device_seen(AuthStyle::AsksAgain, "SW-ASKS").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let refused = open_shell_first_accepted(
        "127.0.0.1",
        &[typed_login("stale-not-a-password")],
        options(port_of(&addr)),
        store,
        120,
        30,
        None,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(
        seen.passwords_given_again
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the typed password is given to the first ask and to no other"
    );
    assert_eq!(users_offered(&seen), ["typed-user"]);
}

/// A device that takes only keyboard-interactive and asks for the password
/// in other words ("Response:", a translated prompt, one an administrator
/// wrote) is logged in to: its one hidden question in the first round is
/// answered with the password, once.
#[tokio::test]
async fn a_hidden_question_in_other_words_is_answered_with_the_password_once() {
    let (addr, seen) = start_device_seen(AuthStyle::OtherWords, "EDGE-FW-01").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let device = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await
    .expect("the one hidden question is the password's");
    assert_eq!(device.hostname(), "EDGE-FW-01");
    device.close().await;
    assert_eq!(
        *seen.answers.lock().unwrap(),
        vec![vec!["correct-horse".to_string()]]
    );
    assert_eq!(
        seen.password_method
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the device takes no password method and was offered none"
    );
}

/// The same device with a password it does not take asks again, and is
/// not given the password a second time: the second question gets
/// nothing, and the login is refused.
#[tokio::test]
async fn a_hidden_question_asked_again_is_not_given_the_password_again() {
    let (addr, seen) = start_device_seen(AuthStyle::OtherWords, "EDGE-FW-02").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let refused = Device::connect(
        "127.0.0.1",
        &creds("not-the-password"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(
        *seen.answers.lock().unwrap(),
        vec![vec!["not-the-password".to_string()], vec![String::new()]],
        "the password goes to the first ask and to no other"
    );
}

/// A first question that is a second factor's is not answered with the
/// password, hidden and alone as it is.
#[tokio::test]
async fn a_passcode_question_is_never_answered_with_the_password() {
    let (addr, seen) = start_device_seen(AuthStyle::PasscodeFirst, "EDGE-FW-03").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let refused = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(*seen.answers.lock().unwrap(), vec![vec![String::new()]]);
}

/// A password the device refused by the password method is not given to
/// it again at a question in other words: it went once.
#[tokio::test]
async fn a_refused_password_is_not_given_again_at_a_question_in_other_words() {
    let (addr, seen) = start_device_seen(AuthStyle::OtherWordsAfterPassword, "EDGE-FW-04").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let refused = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(
        seen.password_method
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(*seen.answers.lock().unwrap(), vec![vec![String::new()]]);
}

fn engine_handshake(banner: Option<BannerAnswer>) -> Handshake {
    Handshake {
        legacy: false,
        patience: Duration::from_secs(10),
        keepalive: None,
        banners: banner.into_iter().collect(),
    }
}

/// A device that has a notice accepted at the SSH login is opened by a
/// session that carries the notice's question and its answer: the password
/// goes to the password's question, the answer to the notice's.
#[tokio::test]
async fn a_notice_at_the_login_is_answered_with_what_the_handshake_carries() {
    let (addr, seen) = start_device_seen(AuthStyle::NoticeAtLogin, "EDGE-FW-05").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let device = Device::open_for_engine(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        &engine_handshake(Some(BannerAnswer {
            prompt: "Do you accept".into(),
            answer: "yes".into(),
        })),
        None,
    )
    .await
    .map_err(|refused| refused.error)
    .expect("the notice is accepted and the session opens");
    device.close().await;
    assert_eq!(
        *seen.answers.lock().unwrap(),
        vec![vec!["correct-horse".to_string()], vec!["yes".to_string()]]
    );
}

/// A session that carries several notices (it does not yet know what the
/// device is) answers the device's own with that notice's answer, and
/// gives the others' answers to nothing.
#[tokio::test]
async fn a_notice_at_the_login_is_answered_from_among_several_carried() {
    let (addr, seen) = start_device_seen(AuthStyle::NoticeAtLogin, "EDGE-FW-09").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let handshake = Handshake {
        banners: vec![
            BannerAnswer {
                prompt: "(Press 'a' to accept):".into(),
                answer: "a".into(),
            },
            BannerAnswer {
                prompt: "Do you accept".into(),
                answer: "yes".into(),
            },
        ],
        ..engine_handshake(None)
    };
    let device = Device::open_for_engine(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        &handshake,
        None,
    )
    .await
    .map_err(|refused| refused.error)
    .expect("the notice is accepted and the session opens");
    device.close().await;
    assert_eq!(
        *seen.answers.lock().unwrap(),
        vec![vec!["correct-horse".to_string()], vec!["yes".to_string()]]
    );
}

/// With nothing carried for it the notice is answered with nothing, and
/// never with the password: by an engine's session and by any other.
#[tokio::test]
async fn a_notice_at_the_login_with_no_answer_carried_gets_nothing() {
    let expected = vec![vec!["correct-horse".to_string()], vec![String::new()]];

    let (addr, seen) = start_device_seen(AuthStyle::NoticeAtLogin, "EDGE-FW-06").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let refused = Device::open_for_engine(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        &engine_handshake(None),
        None,
    )
    .await
    .map_err(|refused| refused.error);
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(*seen.answers.lock().unwrap(), expected);

    let (addr, seen) = start_device_seen(AuthStyle::NoticeAtLogin, "EDGE-FW-07").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let refused = Device::connect(
        "127.0.0.1",
        &creds("correct-horse"),
        options(port_of(&addr)),
        store,
        None,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(*seen.answers.lock().unwrap(), expected);
}

// --- A login asked for again in the shell ----------------------------------
//
// Built from documentation, not from a device: a Cisco AireOS wireless
// controller takes any SSH login and asks for the user name and the password
// again in its shell before its first prompt (the Cisco Wireless Controller
// Command Reference; netmiko's cisco_wlc_ssh.py answers it the same way).

/// What a device with a login of its own in the shell does before its
/// prompt.
#[derive(Clone, Copy, PartialEq)]
enum ShellAsks {
    /// `User:`, then `Password:`, as a controller does.
    Login,
    /// Nothing: a notice that names a user, then its prompt.
    NoticeOnly,
    /// A line that holds the question among other words, and no prompt.
    AmongOtherWords,
}

#[derive(Clone)]
struct ShellLoginDevice {
    asks: ShellAsks,
    /// The password its shell takes.
    password: &'static str,
    /// The line being typed, and every line typed so far.
    line: Arc<std::sync::Mutex<String>>,
    typed: Arc<std::sync::Mutex<Vec<String>>>,
}

const CONTROLLER_PROMPT: &str = "(Cisco Controller) >";

impl server::Handler for ShellLoginDevice {
    type Error = russh::Error;

    // Any SSH login is taken: the shell asks for the real one.
    async fn auth_password(&mut self, _user: &str, _password: &str) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cw: u32,
        _rh: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        let greeting = match self.asks {
            ShellAsks::Login => "\r\n(Cisco Controller) \r\nUser: ".to_string(),
            ShellAsks::NoticeOnly => {
                format!("\r\nLast User: admin from 192.0.2.9\r\n{CONTROLLER_PROMPT}")
            }
            ShellAsks::AmongOtherWords => "\r\nAuthorised User: ".to_string(),
        };
        session.data(channel, greeting.into_bytes())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        for b in data {
            if *b != b'\n' && *b != b'\r' {
                self.line.lock().unwrap().push(*b as char);
                continue;
            }
            let line = std::mem::take(&mut *self.line.lock().unwrap());
            let before = {
                let mut typed = self.typed.lock().unwrap();
                typed.push(line.clone());
                typed.len() - 1
            };
            let reply = match (self.asks, before) {
                (ShellAsks::Login, 0) => format!("{line}\r\nPassword:"),
                (ShellAsks::Login, 1) if line == self.password => {
                    format!("\r\n{CONTROLLER_PROMPT}")
                }
                (ShellAsks::Login, 1) => "\r\nUser: ".to_string(),
                (ShellAsks::AmongOtherWords, _) => String::new(),
                _ => format!("{line}\r\n\r\nIncorrect usage.  Use the '?' or <TAB> key to list commands.\r\n\r\n{CONTROLLER_PROMPT}"),
            };
            session.data(channel, reply.into_bytes())?;
        }
        Ok(())
    }
}

/// The device's address, and every line typed in its shell.
async fn start_shell_login_device(
    asks: ShellAsks,
    password: &'static str,
) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
        .expect("generate host key");
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let typed: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&typed);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let config = Arc::clone(&config);
            let handler = ShellLoginDevice {
                asks,
                password,
                line: Arc::default(),
                typed: Arc::clone(&typed),
            };
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, handler).await;
            });
        }
    });
    (addr.to_string(), seen)
}

/// A controller that asks for the login again in its shell is answered
/// with the login its SSH server has just taken: the user name at `User:`,
/// the password at `Password:`, each once, and the session goes on to its
/// prompt. Left at `User:`, the login read ran out of time and the
/// controller was a device that stopped responding.
#[tokio::test]
async fn a_login_asked_for_again_in_the_shell_is_answered_and_the_prompt_reached() {
    let (addr, typed) = start_shell_login_device(ShellAsks::Login, "correct-horse").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut opts = options(port_of(&addr));
    opts.command_timeout = Duration::from_secs(3);
    let device = Device::connect("127.0.0.1", &creds("correct-horse"), opts, store, None)
        .await
        .expect("the shell's login is answered");
    assert_eq!(device.hostname(), "Cisco Controller");
    let typed_at_login: Vec<String> = typed.lock().unwrap().iter().take(2).cloned().collect();
    assert_eq!(typed_at_login, ["admin", "correct-horse"]);
    device.close().await;
}

/// The user name asked for again after the password is a refused login,
/// and nothing is typed a second time.
#[tokio::test]
async fn a_login_refused_in_the_shell_is_a_refused_login_and_is_not_typed_again() {
    let (addr, typed) = start_shell_login_device(ShellAsks::Login, "another-fixture").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut opts = options(port_of(&addr));
    opts.command_timeout = Duration::from_secs(3);
    let refused = Device::connect("127.0.0.1", &creds("correct-horse"), opts, store, None).await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(*typed.lock().unwrap(), ["admin", "correct-horse"]);
}

/// Nothing of a login is typed where the device did not ask for one: at a
/// notice that names a user before the prompt, and at a line that holds
/// the question among other words.
#[tokio::test]
async fn a_login_is_typed_in_a_shell_only_at_its_own_question() {
    let (addr, typed) = start_shell_login_device(ShellAsks::NoticeOnly, "correct-horse").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut opts = options(port_of(&addr));
    opts.command_timeout = Duration::from_secs(3);
    let device = Device::connect("127.0.0.1", &creds("correct-horse"), opts, store, None)
        .await
        .expect("a device at its prompt");
    let typed = typed.lock().unwrap().clone();
    assert!(
        !typed.iter().any(|l| l == "admin" || l == "correct-horse"),
        "{typed:?}"
    );
    device.close().await;

    let (addr, typed) = start_shell_login_device(ShellAsks::AmongOtherWords, "correct-horse").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut opts = options(port_of(&addr));
    opts.command_timeout = Duration::from_secs(2);
    let quiet = Device::connect("127.0.0.1", &creds("correct-horse"), opts, store, None).await;
    assert!(
        matches!(&quiet, Err(e) if e.timed_out_logging_in()),
        "{:?}",
        quiet.err()
    );
    assert!(
        typed.lock().unwrap().is_empty(),
        "{:?}",
        typed.lock().unwrap()
    );
}
