//! A Windows server signed in to over SSH, and one script run on it.
//!
//! The server's own OpenSSH service is what answers. Each script is run
//! by a PowerShell started for it on a channel of its own, with no
//! terminal: the script is that PowerShell's standard input
//! ([`super::script`]), and what it writes comes back as two streams.
//!
//! The service does not end a program when its channel or its connection
//! goes: what was started stays on the server. A script that is given up
//! on (for time, for size, because whoever asked for it no longer waits,
//! or because the connection went under it) is therefore ended there by
//! the number of its process, on a second channel or over a new
//! connection, before anything else is done. A script whose exit status
//! has come is over, and nothing is ended after it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Remote, Running, SshError, SshOptions, Wrote};
use zeroize::Zeroizing;

use super::script::{self, DefaultShell};

/// How long a server is given to take the connection.
const CONNECT: Duration = Duration::from_secs(10);
/// How long the line that starts PowerShell is given to say it holds the
/// secrets, and a short command of this module to answer.
const ANSWER: Duration = Duration::from_secs(30);
/// How long a script that has ended is waited on for the rest of what it
/// wrote and for its channel to close.
const TAIL: Duration = Duration::from_secs(5);
/// The most a script may write before it is ended.
const MOST_OUTPUT: usize = 4 * 1024 * 1024;
/// How much of a script is written to the server at a time.
const PIECE: usize = 32 * 1024;

/// A value a script is given beside its text, as `$name`.
pub(crate) struct Secret {
    pub name: String,
    pub value: Zeroizing<String>,
}

/// What a script wrote and how it ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Output {
    pub stdout: String,
    pub stderr: String,
    /// The exit code; none where the script was ended. Never 0 for a
    /// script that PowerShell did not start.
    pub code: Option<i32>,
    /// Why Corelens ended the script, where it did.
    pub ended: Option<Ended>,
    /// Whether PowerShell came to the script: the line it writes first
    /// was there. Where it is not and nothing ended the script early,
    /// nothing of the script was run.
    pub started: bool,
    /// Where the script was given up on: whether its process is not
    /// known to be gone from the server.
    pub left_running: bool,
    /// The script ended by itself, and wrote more than is read: what is
    /// here is the beginning of it.
    pub cut: bool,
}

impl Output {
    /// Whether the script ended because the server's execution policy
    /// would not load a script file or a module: PowerShell's own words
    /// for that refusal.
    pub fn stopped_by_execution_policy(&self) -> bool {
        let said = self.stderr.to_ascii_lowercase();
        said.contains("running scripts is disabled on this system")
            || said.contains("about_execution_policies")
            || (said.contains("pssecurityexception") && said.contains("unauthorizedaccess"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    /// It outlasted its limit.
    TooLong,
    /// It wrote more than is read.
    TooMuch,
    /// The channel closed or the connection went before its exit status
    /// came.
    Lost,
    /// Whoever asked for it no longer waits for it.
    Stopped,
}

/// The word that a script is no longer waited for. One that never comes
/// is as good as none: a script is then run to its own end.
pub(crate) struct Stop(Option<tokio::sync::watch::Receiver<bool>>);

/// The side that says so.
pub(crate) struct Stopper(tokio::sync::watch::Sender<bool>);

impl Stopper {
    pub fn stop(&self) {
        let _ = self.0.send(true);
    }
}

impl Stop {
    /// For a script nothing gives up on.
    #[cfg(test)]
    pub fn never() -> Stop {
        Stop(None)
    }

    pub fn pair() -> (Stopper, Stop) {
        let (tx, rx) = tokio::sync::watch::channel(false);
        (Stopper(tx), Stop(Some(rx)))
    }

    pub(super) fn is_asked(&self) -> bool {
        self.0.as_ref().is_some_and(|rx| *rx.borrow())
    }

    /// Comes back once the word is given, and never where it cannot be.
    async fn asked(&mut self) {
        if let Some(rx) = &mut self.0 {
            if rx.wait_for(|stop| *stop).await.is_ok() {
                return;
            }
        }
        std::future::pending::<()>().await;
    }
}

/// Why a server could not be signed in to or a script not run.
#[derive(Debug)]
pub(crate) enum Failed {
    /// The connection or the login.
    Ssh(SshError),
    /// The same, over WinRM.
    WinRm(corelens_winrm::WinRmError),
    /// Refused here, before anything was started on the server.
    Script(String),
    /// The account's default shell on the server is one this script
    /// cannot be handed through whole: it is given a secret, or holds
    /// letters outside ASCII.
    Shell(String),
    /// The line that starts PowerShell did not say it is ready for the
    /// script.
    NotReady(String),
}

impl Failed {
    /// Whether the server refused the login.
    pub fn login_refused(&self) -> bool {
        matches!(
            self,
            Failed::Ssh(SshError::AuthFailed { .. })
                | Failed::WinRm(corelens_winrm::WinRmError::LoginRefused)
        )
    }
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::Ssh(e) => write!(f, "{e}"),
            Failed::WinRm(e) => write!(f, "{e}"),
            Failed::Script(why) => write!(f, "the script was not sent: {why}"),
            Failed::Shell(said) => write!(
                f,
                "the script was not sent: the default shell of this account on the server is neither cmd.exe nor PowerShell, so a secret, or a script with letters outside ASCII, cannot be handed to it whole (asked which shell it is, it answered {said:?})"
            ),
            Failed::NotReady(said) => write!(
                f,
                "the script was not sent: PowerShell on the server did not say it was ready for it{}",
                if said.trim().is_empty() {
                    String::new()
                } else {
                    format!(" (it wrote: {})", said.trim())
                }
            ),
        }
    }
}

/// How a server is dialled: kept so that a script can still be ended on
/// the server where the connection it ran over is gone.
struct Dialled {
    address: String,
    credentials: Credentials,
    options: SshOptions,
    store: Arc<Mutex<HostKeyStore>>,
}

/// A server signed in to.
pub(crate) struct Session {
    remote: Remote,
    dialled: Dialled,
    /// The account's default shell, once asked: the shell where it is one
    /// this module knows, else what the server answered.
    shell: Option<Result<DefaultShell, String>>,
}

impl Session {
    /// Signs in to the server at `address`, once, its host key checked
    /// against `store` before the login is sent. `options` names the port:
    /// the caller's, as for every session the application opens.
    pub async fn connect(
        address: &str,
        options: SshOptions,
        username: &str,
        password: &str,
        store: Arc<Mutex<HostKeyStore>>,
    ) -> Result<Session, Failed> {
        let credentials = Credentials {
            username: username.to_string(),
            password: corelens_discover::ssh::Secret::new(password),
            enable_password: None,
        };
        let mut options = options;
        options.connect_timeout = CONNECT;
        let remote = Remote::connect(address, &credentials, options.clone(), Arc::clone(&store))
            .await
            .map_err(Failed::Ssh)?;
        Ok(Session {
            remote,
            dialled: Dialled {
                address: address.to_string(),
                credentials,
                options,
                store,
            },
            shell: None,
        })
    }

    pub async fn close(self) {
        self.remote.close().await;
    }

    /// Runs one short line of this module's own and gives back what it
    /// wrote on both streams, and its exit status where one came.
    async fn ask(remote: &Remote, line: &str) -> Result<(String, Option<u32>), SshError> {
        let mut running = remote.start(line).await?;
        let _ = running.end_input().await;
        let mut said = Vec::new();
        let mut status = None;
        let until = Instant::now() + ANSWER;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match running.next(left).await {
                Wrote::Out(b) | Wrote::Err(b) => said.extend_from_slice(&b),
                Wrote::Exit(code) => status = Some(code),
                Wrote::Closed | Wrote::Quiet => break,
            }
        }
        running.close().await;
        Ok((String::from_utf8_lossy(&said).into_owned(), status))
    }

    /// [`Session::ask`] over this session's connection.
    #[cfg(test)]
    pub async fn ask_for_tests(s: &Session, line: &str) -> (String, Option<u32>) {
        Self::ask(&s.remote, line).await.unwrap()
    }

    /// The account's default shell on the server, asked once: the shell,
    /// or what the server answered where it is neither of the two known.
    async fn default_shell(&mut self) -> Result<Result<DefaultShell, String>, Failed> {
        if let Some(shell) = &self.shell {
            return Ok(shell.clone());
        }
        let (said, _) = Self::ask(&self.remote, script::WHICH_SHELL)
            .await
            .map_err(Failed::Ssh)?;
        let shell = script::shell_that_said(&said)
            .ok_or_else(|| said.trim().chars().take(80).collect::<String>());
        self.shell = Some(shell.clone());
        Ok(shell)
    }

    /// Ends the process `pid` on the server, and what it started. Over
    /// this connection, or over a new one where this one is gone. Whether
    /// it is known to be gone: by the exit status of the system's own
    /// `taskkill`, whose words differ with the server's language.
    async fn end(&self, pid: u32) -> bool {
        let line = script::end_line(self.shell.as_ref().and_then(|s| s.as_ref().ok()), pid);
        if self.remote.is_open() {
            if let Ok((_, status)) = Self::ask(&self.remote, &line).await {
                if script::ended_by(status) {
                    return true;
                }
            }
        }
        let d = &self.dialled;
        let Ok(again) = Remote::connect(
            &d.address,
            &d.credentials,
            d.options.clone(),
            Arc::clone(&d.store),
        )
        .await
        else {
            return false;
        };
        let status = Self::ask(&again, &line).await.ok().and_then(|(_, s)| s);
        again.close().await;
        script::ended_by(status)
    }

    /// Runs `script` with `secrets` beside it, for no longer than
    /// `limit`, and no longer than `stop` lets it.
    pub async fn run(
        &mut self,
        script: &str,
        secrets: &[Secret],
        limit: Duration,
        stop: &mut Stop,
    ) -> Result<Output, Failed> {
        // Refused here, before anything is started on the server.
        let given = script::text(script, secrets).map_err(Failed::Script)?;
        // Through a shell that is known, PowerShell is started by a line
        // that first has it read its input as UTF-8 and takes the secrets.
        // Through any other only the plain line is sure to arrive as it
        // was written, and that carries a script in ASCII and no secret.
        let names: Vec<&str> = secrets.iter().map(|s| s.name.as_str()).collect();
        let (line, waits) = match self.default_shell().await? {
            Ok(shell) => (script::start_line(shell, &names), true),
            Err(_) if secrets.is_empty() && script.is_ascii() => (script::PLAIN.to_string(), false),
            Err(said) => return Err(Failed::Shell(said)),
        };
        let mut running = self.remote.start(&line).await.map_err(Failed::Ssh)?;
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        if waits {
            match hand_over(&mut running, secrets).await {
                // What came after the line that says it is ready is the
                // script's already.
                Ok((after, beside)) => {
                    out = after;
                    err = beside;
                }
                Err(e) => {
                    running.close().await;
                    return Err(e);
                }
            }
        }
        // Given up on before a letter of it was written: it is not sent.
        if stop.is_asked() {
            running.close().await;
            return Ok(Output {
                ended: Some(Ended::Stopped),
                ..Output::default()
            });
        }
        let until = Instant::now() + limit;
        let mut status: Option<u32> = None;
        let mut ended = None;
        // Once the exit status has come, or the script could not be
        // written whole, only what is left of the answer is waited for.
        let mut tail: Option<Instant> = None;
        let mut unwritten = false;
        for piece in given.as_bytes().chunks(PIECE) {
            if running.write(piece).await.is_err() {
                unwritten = true;
                tail = Some(Instant::now() + TAIL);
                break;
            }
        }
        if !unwritten {
            let _ = running.end_input().await;
        }
        let mut pid: Option<u32> = None;
        let mut cut = false;
        loop {
            if pid.is_none() {
                pid = started_as(&out, false);
            }
            let deadline = tail.unwrap_or(until);
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                if status.is_none() {
                    ended = Some(if unwritten {
                        Ended::Lost
                    } else {
                        Ended::TooLong
                    });
                }
                break;
            }
            let next = tokio::select! {
                biased;
                () = stop.asked(), if status.is_none() => {
                    ended = Some(Ended::Stopped);
                    break;
                }
                next = running.next(left) => next,
            };
            match next {
                Wrote::Out(b) => out.extend_from_slice(&b),
                Wrote::Err(b) => err.extend_from_slice(&b),
                Wrote::Exit(code) => {
                    status = Some(code);
                    tail = Some(Instant::now() + TAIL);
                }
                Wrote::Closed => {
                    // Closed with no exit status: the connection went, or
                    // the server let go of the channel, and the script may
                    // be running still.
                    if status.is_none() {
                        ended = Some(Ended::Lost);
                    }
                    break;
                }
                Wrote::Quiet => {}
            }
            if out.len() + err.len() > MOST_OUTPUT {
                // A script that has ended is not ended again: the number
                // of its process may be another's by now.
                if status.is_some() {
                    cut = true;
                } else {
                    ended = Some(Ended::TooMuch);
                }
                break;
            }
        }
        // Given up on before its first line came: that line is waited for
        // a little, since without the number on it nothing can be ended.
        if pid.is_none() && matches!(ended, Some(e) if e != Ended::Lost) {
            let until = Instant::now() + TAIL;
            while pid.is_none() && status.is_none() {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                match running.next(left).await {
                    Wrote::Out(b) => {
                        if out.len() <= MOST_OUTPUT {
                            out.extend_from_slice(&b);
                        }
                        pid = started_as(&out, false);
                    }
                    Wrote::Err(_) | Wrote::Quiet => {}
                    Wrote::Exit(code) => status = Some(code),
                    Wrote::Closed => break,
                }
            }
        }
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace("\r\n", "\n");
        let stdout = text(&out);
        let stderr = text(&err);
        let found = script::written(&stdout, true);
        let started = found.is_some();
        // Given up on while it may still be running on the server: it is
        // ended there. Not one whose exit status came: it is over.
        let mut left_running = false;
        if ended.is_some() && status.is_none() {
            left_running = match found.as_ref().map(|f| f.pid).or(pid) {
                Some(pid) => !self.end(pid).await,
                None => true,
            };
        }
        running.close().await;
        let (wrote, code) = match &found {
            Some(f) => script::finished(&f.after),
            None => ("", None),
        };
        let status = status.map(|s| s as i32);
        // The code the block wrote last is the script's own, which the
        // server's shell may have made 0 or 1 of. A script can write such
        // a line itself, though: where the channel says it failed, a line
        // that says it did not is not believed.
        let disagree = matches!((code, status), (Some(0), Some(s)) if s != 0);
        let code = match ended {
            Some(_) => None,
            None if disagree => status,
            None => code
                .or(status)
                // A script that never started did not succeed, whatever
                // PowerShell's own end said.
                .map(|c| if !started && c == 0 { 1 } else { c }),
        };
        Ok(Output {
            stdout: match &found {
                Some(f) if disagree => format!("{}{}", f.before, f.after),
                Some(f) => format!("{}{wrote}", f.before),
                None => stdout,
            },
            stderr,
            code,
            ended,
            started,
            left_running,
            cut,
        })
    }
}

/// The number of the process on the line the block writes first, once
/// that line is there in what has come so far.
fn started_as(out: &[u8], over: bool) -> Option<u32> {
    script::written(&String::from_utf8_lossy(out), over).map(|f| f.pid)
}

/// Writes each secret as one line and waits for the line that says they
/// are held. Nothing else is written before that line: what reads the
/// secrets may take more of the input than one line at a time. The line
/// is read through its end, and what came after it on standard output,
/// and all that came on standard error, is given back: it belongs to what
/// runs next.
async fn hand_over(
    running: &mut Running,
    secrets: &[Secret],
) -> Result<(Vec<u8>, Vec<u8>), Failed> {
    for s in secrets {
        let mut line = Zeroizing::new(String::with_capacity(s.value.len() + 2));
        line.push_str(&s.value);
        line.push_str("\r\n");
        running.write(line.as_bytes()).await.map_err(Failed::Ssh)?;
    }
    let until = Instant::now() + ANSWER;
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let not_ready = |out: &[u8], err: &[u8]| {
        let said = [out, err]
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        Failed::NotReady(said.chars().take(400).collect())
    };
    loop {
        if let Some(after) = script::after_ready(&out) {
            return Ok((out[after..].to_vec(), err));
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(not_ready(&out, &err));
        }
        match running.next(left).await {
            Wrote::Out(b) => out.extend_from_slice(&b),
            Wrote::Err(b) => err.extend_from_slice(&b),
            Wrote::Exit(_) | Wrote::Quiet => {}
            Wrote::Closed => return Err(not_ready(&out, &err)),
        }
    }
}
