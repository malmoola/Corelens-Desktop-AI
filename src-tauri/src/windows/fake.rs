//! A fake Windows server on loopback for the tests: an SSH service that
//! takes one login, hands each line to a default shell the test chose,
//! and answers the lines this module sends the way a server was seen to.
//!
//! It runs no PowerShell. A script it is given is taken apart the way
//! the text is built (the statements before the block, the block), what
//! the test said the script writes is written between the block's first
//! and last lines, and everything it was sent is kept for the test to
//! read. Every value is an obvious fixture.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};

use super::script;

/// The shell the server's SSH service hands a line to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    Cmd,
    PowerShell,
    /// One of another family, which leaves the probe's second word half
    /// eaten.
    Other,
}

/// What the script writes and how it ends.
#[derive(Debug, Clone)]
pub(crate) struct Says {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

impl Says {
    pub fn ok(stdout: &str) -> Says {
        Says {
            stdout: stdout.into(),
            stderr: String::new(),
            code: 0,
        }
    }
}

/// What the server was sent.
#[derive(Debug, Clone, Default)]
pub(crate) struct Seen {
    pub connections: usize,
    /// Logins taken, and logins refused.
    pub logins: usize,
    pub refused: usize,
    /// Every line a channel was asked to run, as it arrived.
    pub command_lines: Vec<String>,
    /// The scripts' own lines, as they stood inside the block.
    pub scripts: Vec<String>,
    /// Everything that arrived on the standard input of a PowerShell that
    /// reads a script.
    pub stdin: Vec<String>,
    /// Each secret a starting line read, by its variable's name.
    pub secrets: Vec<(String, String)>,
    /// Whether anything but the secrets arrived before the line that
    /// says they are held was written.
    pub early: bool,
    /// How many sessions with a terminal of their own were opened.
    pub shells: usize,
    /// The processes asked to be ended, and those still running.
    pub ended: Vec<u32>,
    pub running: Vec<u32>,
}

struct Shared {
    login: String,
    password: String,
    says: Says,
    shell: Takes,
    /// A script writes its first line and then nothing, until ended.
    hangs: bool,
    /// The variables a starting line set do not reach the script.
    loses_secrets: bool,
    /// What the system's own programs write is in another language.
    other_language: bool,
    /// The line that says PowerShell is ready and the end of that line
    /// arrive as two messages.
    ready_in_two: bool,
    /// What the shell writes before it hands the script on.
    banner: String,
    /// A script ends without the line the block writes last, as one does
    /// that ends its own PowerShell.
    no_last_line: bool,
    /// A script's exit status arrives before what it wrote.
    status_first: bool,
    seen: Seen,
    next_pid: u32,
    /// The channel each running script is on.
    scripts: HashMap<u32, (russh::server::Handle, ChannelId)>,
}

pub(crate) struct Fake {
    pub port: u16,
    /// Its host key's fingerprint, as a client sees it.
    pub fingerprint: String,
    shared: Arc<Mutex<Shared>>,
}

impl Fake {
    pub async fn start(login: &str, password: &str, says: Says) -> Fake {
        Fake::start_as(login, password, says, Takes::PowerShell).await
    }

    pub async fn start_as(login: &str, password: &str, says: Says, shell: Takes) -> Fake {
        Fake::start_offering(login, password, says, shell, None).await
    }

    /// A server that takes a login by key alone: it names no way to send
    /// a password.
    pub async fn start_taking_no_password(login: &str, password: &str) -> Fake {
        let keys = russh::MethodSet::from(&[russh::MethodKind::PublicKey][..]);
        Fake::start_offering(login, password, Says::ok(""), Takes::PowerShell, Some(keys)).await
    }

    async fn start_offering(
        login: &str,
        password: &str,
        says: Says,
        shell: Takes,
        methods: Option<russh::MethodSet>,
    ) -> Fake {
        let key =
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .expect("a host key");
        let fingerprint = key
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();
        let mut config = server::Config {
            inactivity_timeout: Some(Duration::from_secs(30)),
            auth_rejection_time: Duration::from_millis(1),
            keys: vec![key],
            ..Default::default()
        };
        if let Some(methods) = methods {
            config.methods = methods;
        }
        let config = Arc::new(config);
        let shared = Arc::new(Mutex::new(Shared {
            login: login.into(),
            password: password.into(),
            says,
            shell,
            hangs: false,
            loses_secrets: false,
            other_language: false,
            ready_in_two: false,
            banner: String::new(),
            no_last_line: false,
            status_first: false,
            seen: Seen::default(),
            next_pid: 4000,
            scripts: HashMap::new(),
        }));
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("a port");
        let port = listener.local_addr().unwrap().port();
        let all = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                all.lock().unwrap().seen.connections += 1;
                let handler = Connection {
                    shared: Arc::clone(&all),
                    channels: HashMap::new(),
                };
                let config = Arc::clone(&config);
                tokio::spawn(async move {
                    let _ = server::run_stream(config, stream, handler).await;
                });
            }
        });
        Fake {
            port,
            fingerprint,
            shared,
        }
    }

    pub fn seen(&self) -> Seen {
        let s = self.shared.lock().unwrap();
        let mut seen = s.seen.clone();
        seen.running = s.scripts.keys().copied().collect();
        seen
    }

    /// From here on a script writes its first line and never ends.
    pub fn hang(&self) {
        self.shared.lock().unwrap().hangs = true;
    }

    /// From here on a secret a starting line read does not reach the
    /// script.
    pub fn lose_secrets(&self) {
        self.shared.lock().unwrap().loses_secrets = true;
    }

    /// From here on the system's own programs answer in another language.
    pub fn speak_another_language(&self) {
        self.shared.lock().unwrap().other_language = true;
    }

    /// From here on the line that says PowerShell is ready comes without
    /// its end, which follows in a message of its own.
    pub fn say_ready_in_two(&self) {
        self.shared.lock().unwrap().ready_in_two = true;
    }

    /// From here on the shell writes `banner` before the script's first
    /// line.
    pub fn write_first(&self, banner: &str) {
        self.shared.lock().unwrap().banner = banner.into();
    }

    /// From here on a script ends without the line the block writes last.
    pub fn end_without_the_last_line(&self) {
        self.shared.lock().unwrap().no_last_line = true;
    }

    /// From here on a script's exit status arrives before what it wrote.
    pub fn say_the_status_first(&self) {
        self.shared.lock().unwrap().status_first = true;
    }

    /// Ends every connection a script is running over, and leaves the
    /// scripts running: the service does not end a program with its
    /// connection.
    pub async fn cut(&self) {
        let handles: Vec<russh::server::Handle> = {
            let s = self.shared.lock().unwrap();
            s.scripts.values().map(|(h, _)| h.clone()).collect()
        };
        for handle in handles {
            let _ = handle
                .disconnect(
                    russh::Disconnect::ByApplication,
                    String::new(),
                    String::new(),
                )
                .await;
        }
    }
}

/// What a channel is doing.
enum Doing {
    /// A starting line waits for this many secret lines, for these names.
    Secrets { names: Vec<String>, got: Vec<u8> },
    /// A PowerShell reads its script, with these variables set.
    Script {
        env: HashMap<String, String>,
        got: Vec<u8>,
    },
    /// A script that never ends.
    Hung,
}

struct Connection {
    shared: Arc<Mutex<Shared>>,
    channels: HashMap<ChannelId, Doing>,
}

impl Connection {
    /// Says PowerShell is ready for the script, in one message or two.
    fn ready(&self, session: &mut Session, channel: ChannelId) -> Result<(), russh::Error> {
        if self.shared.lock().unwrap().ready_in_two {
            session.data(channel, script::READY.as_bytes().to_vec())?;
            session.data(channel, b"\r\n".to_vec())?;
        } else {
            session.data(channel, format!("{}\r\n", script::READY).into_bytes())?;
        }
        Ok(())
    }

    fn finish(session: &mut Session, channel: ChannelId, status: u32) {
        let _ = session.exit_status_request(channel, status);
        let _ = session.eof(channel);
        let _ = session.close(channel);
    }

    /// What the status of a script is by the time it has passed the
    /// service's shell.
    fn status(&self, code: i32) -> u32 {
        match self.shared.lock().unwrap().shell {
            Takes::Cmd => code as u32,
            _ => u32::from(code != 0),
        }
    }

    /// The whole input has arrived: the script is taken apart and
    /// answered.
    fn run(
        &mut self,
        channel: ChannelId,
        env: HashMap<String, String>,
        input: &[u8],
        session: &mut Session,
    ) {
        let text = String::from_utf8_lossy(input).into_owned();
        let lines: Vec<&str> = text.split("\r\n").collect();
        let (says, hangs, pid, banner, no_last_line, status_first) = {
            let mut s = self.shared.lock().unwrap();
            s.seen.stdin.push(text.clone());
            let pid = s.next_pid;
            s.next_pid += 1;
            (
                s.says.clone(),
                s.hangs,
                pid,
                s.banner.clone(),
                s.no_last_line,
                s.status_first,
            )
        };
        // Each secret the text reads must be in the environment.
        for line in &lines {
            if let Some(rest) = line.strip_prefix('$') {
                if let Some((name, _)) =
                    rest.split_once(" = New-Object System.Security.SecureString;")
                {
                    if !env.contains_key(&script::variable(name)) {
                        let _ = session.extended_data(
                            channel,
                            1,
                            format!("{}\r\n", script::NO_SECRET).into_bytes(),
                        );
                        let status = self.status(3);
                        Self::finish(session, channel, status);
                        return;
                    }
                }
            }
        }
        let opens = lines.iter().position(|l| *l == script::OPENS);
        let closes = lines.iter().position(|l| *l == script::CLOSES);
        let (Some(a), Some(b)) = (opens, closes) else {
            // PowerShell could not read it as a statement: nothing ran.
            let _ = session.extended_data(
                channel,
                1,
                b"Missing closing '}' in statement block.\r\n".to_vec(),
            );
            let status = self.status(1);
            Self::finish(session, channel, status);
            return;
        };
        self.shared
            .lock()
            .unwrap()
            .seen
            .scripts
            .push(lines[a + 1..b].join("\n"));
        if !banner.is_empty() {
            let _ = session.data(channel, banner.into_bytes());
        }
        let _ = session.data(
            channel,
            format!("{} {pid}\r\n", script::STARTED).into_bytes(),
        );
        if hangs {
            self.shared
                .lock()
                .unwrap()
                .scripts
                .insert(pid, (session.handle(), channel));
            self.channels.insert(channel, Doing::Hung);
            return;
        }
        if status_first {
            let _ = session.exit_status_request(channel, self.status(says.code));
        }
        if !says.stdout.is_empty() {
            let _ = session.data(channel, says.stdout.clone().into_bytes());
        }
        if !says.stderr.is_empty() {
            let _ = session.extended_data(channel, 1, says.stderr.clone().into_bytes());
        }
        if !no_last_line {
            let _ = session.data(
                channel,
                format!("{} {}\r\n", script::ENDED, says.code).into_bytes(),
            );
        }
        let status = self.status(says.code);
        Self::finish(session, channel, status);
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        let mut s = self.shared.lock().unwrap();
        if user == s.login && password == s.password {
            s.seen.logins += 1;
            Ok(Auth::Accept)
        } else {
            s.seen.refused += 1;
            Ok(Auth::reject())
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

    #[allow(clippy::too_many_arguments)]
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

    /// A session a person types into: the prompt, and nothing more.
    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        self.shared.lock().unwrap().seen.shells += 1;
        session.data(channel, b"PS C:\\Users\\reader> ".to_vec())?;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let line = String::from_utf8_lossy(data).into_owned();
        let shell = {
            let mut s = self.shared.lock().unwrap();
            s.seen.command_lines.push(line.clone());
            s.shell
        };
        if line == script::WHICH_SHELL {
            let said = match shell {
                Takes::Cmd => "Windows_NT $PSVersionTable.PSVersion.Major\r\n",
                Takes::PowerShell => "%OS%\r\n5\r\n",
                Takes::Other => "%OS% .PSVersion.Major\n",
            };
            session.data(channel, said.as_bytes().to_vec())?;
            Self::finish(session, channel, 0);
            return Ok(());
        }
        if let Some(rest) = line.strip_prefix("taskkill /T /F /PID ") {
            // The line may give the program's code on itself; PowerShell
            // makes 0 or 1 of it where the line does not.
            let (pid, whole) = match rest.strip_suffix("; exit $LASTEXITCODE") {
                Some(pid) => (pid, true),
                None => (rest, shell != Takes::PowerShell),
            };
            let pid = pid.parse::<u32>().unwrap_or(0);
            let (was, other_language) = {
                let mut s = self.shared.lock().unwrap();
                s.seen.ended.push(pid);
                (s.scripts.remove(&pid), s.other_language)
            };
            let code = match was {
                Some((handle, on)) => {
                    let _ = handle.close(on).await;
                    let said = if other_language {
                        format!("ERFOLGREICH: Der Prozess mit PID {pid} wurde beendet.\r\n")
                    } else {
                        format!("SUCCESS: The process with PID {pid} has been terminated.\r\n")
                    };
                    session.data(channel, said.into_bytes())?;
                    0
                }
                None => {
                    let said = if other_language {
                        format!("FEHLER: Der Prozess \"{pid}\" wurde nicht gefunden.\r\n")
                    } else {
                        format!("ERROR: The process \"{pid}\" not found.\r\n")
                    };
                    session.extended_data(channel, 1, said.into_bytes())?;
                    128
                }
            };
            Self::finish(
                session,
                channel,
                if whole { code } else { u32::from(code != 0) },
            );
            return Ok(());
        }
        if line == script::PLAIN {
            self.channels.insert(
                channel,
                Doing::Script {
                    env: HashMap::new(),
                    got: Vec::new(),
                },
            );
            return Ok(());
        }
        // A starting line, in the form this server's shell takes.
        let form = match shell {
            Takes::PowerShell => Some(script::DefaultShell::PowerShell),
            Takes::Cmd => Some(script::DefaultShell::Cmd),
            Takes::Other => None,
        };
        let names: Vec<String> = line
            .split("$env:CORELENS_SECRET_")
            .skip(1)
            .filter_map(|rest| rest.split_once(" = ").map(|(n, _)| n.to_string()))
            .collect();
        let named: Vec<&str> = names.iter().map(String::as_str).collect();
        if form.is_some_and(|f| script::start_line(f, &named) == line) {
            // With no secret to read it is ready at once.
            if names.is_empty() {
                self.ready(session, channel)?;
                self.channels.insert(
                    channel,
                    Doing::Script {
                        env: HashMap::new(),
                        got: Vec::new(),
                    },
                );
                return Ok(());
            }
            self.channels.insert(
                channel,
                Doing::Secrets {
                    names,
                    got: Vec::new(),
                },
            );
            return Ok(());
        }
        session.extended_data(
            channel,
            1,
            b"The string is missing the terminator.\r\n".to_vec(),
        )?;
        Self::finish(session, channel, 1);
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match self.channels.get_mut(&channel) {
            Some(Doing::Script { got, .. }) => got.extend_from_slice(data),
            Some(Doing::Secrets { names, got }) => {
                got.extend_from_slice(data);
                let text = String::from_utf8_lossy(got).into_owned();
                let lines: Vec<&str> = text.split("\r\n").collect();
                // Every secret's line has arrived, each ended.
                if lines.len() > names.len() {
                    let mut env = HashMap::new();
                    let mut s = self.shared.lock().unwrap();
                    for (name, value) in names.iter().zip(&lines) {
                        s.seen.secrets.push((name.clone(), (*value).to_string()));
                        if !s.loses_secrets {
                            env.insert(script::variable(name), (*value).to_string());
                        }
                    }
                    // What arrived with them would be lost on a server.
                    if lines[names.len()..].iter().any(|l| !l.is_empty()) {
                        s.seen.early = true;
                    }
                    drop(s);
                    self.ready(session, channel)?;
                    self.channels.insert(
                        channel,
                        Doing::Script {
                            env,
                            got: Vec::new(),
                        },
                    );
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(Doing::Script { env, got }) = self.channels.remove(&channel) {
            self.run(channel, env, &got, session);
        }
        Ok(())
    }
}
