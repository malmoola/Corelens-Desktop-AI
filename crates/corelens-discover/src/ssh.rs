//! SSH to a network device.
//!
//! Not a general SSH client. It does the one conversation network equipment
//! expects: log in, take a terminal, stop it paging, run commands, read until
//! the prompt comes back.
//!
//! ## Duo
//!
//! Push-only, which is simpler than it sounds. The device asks Duo over RADIUS
//! and the SSH authentication simply blocks until the push is approved on the
//! phone. There is nothing to type, so there is no prompt to show and no answer
//! to collect — the client responds to the password challenge, responds to
//! anything after it with an empty answer, and waits.
//!
//! Two consequences fall out of that and are enforced here rather than left to
//! the caller. Authentication needs a much longer deadline than a connection
//! does, because a person has to reach for their phone; and only one device can
//! be authenticated at a time, because nobody can approve sixty-four pushes at
//! once.

use std::sync::Arc;
use std::time::Duration;

use russh::client::{self, KeyboardInteractiveAuthResponse};
use russh::keys::ssh_key::HashAlg;
use russh::keys::PublicKeyOrCertificate;
use russh::{cipher, kex, mac, Preferred};
use russh::{ChannelMsg, Disconnect};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::cli::{extract_output, find_prompt, prompt_drawn, Prompt};
use crate::outbox::Outbox;
use crate::screen::Screen;

/// How long a close waits for the device to acknowledge it.
pub(crate) const CLOSE_WAIT: Duration = Duration::from_secs(10);

/// How long a write may wait for the connection to take it. A line is a few
/// bytes; a connection that takes none in this time has stopped, and waiting
/// on is waiting for the operating system to give it up.
pub(crate) const WRITE_WAIT: Duration = Duration::from_secs(15);

/// The terminal Corelens claims to be when it opens a shell, and the answer it
/// gives when a device asks how big that terminal is. The two must
/// agree: a device that measures the screen and is told something other than
/// what was negotiated will wrap its output in the wrong place.
const PTY_COLS: u16 = 200;
const PTY_ROWS: u16 = 200;

/// The most a single command's output may grow to before it is abandoned.
/// A device left in `terminal monitor`, or a `show log` that never
/// pages, otherwise streams for the whole `command_timeout` into a string that
/// only ever grows, with the screen rendered on every chunk. Thirty-two
/// megabytes is several times the largest running-config or forwarding table
/// a real device produces, and far short of what would hurt.
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

/// How long a device must say nothing before a line that reads like a
/// prompt, but is not plainly the session's own, is believed to be one.
///
/// A command that changes the prompt (a jump to another device, a firewall's
/// diagnostic shell) ends at a prompt nobody has seen yet, and waits this
/// long to be believed. A line of output that only looks like a prompt is
/// followed by the rest of the output well inside it.
pub(crate) const PROMPT_QUIET: Duration = Duration::from_millis(1000);

/// How long the next command waits for the answer to one that was given up
/// on to end, before it is itself given up on without being sent.
const BACK_IN_STEP: Duration = Duration::from_secs(20);

/// What one read of the channel came to.
struct Reading {
    /// Everything the device sent.
    raw: String,
    /// The prompt it ended at, if it ended at one.
    prompt: Option<Prompt>,
    /// The channel closed, or the device said it had no more to send,
    /// before a prompt was drawn.
    closed: bool,
}
use crate::hostkeys::{changed_key_message, HostKeyStore, HostKeyVerdict};

/// A password, kept out of anything that prints.
///
/// The point is the `Debug` implementation: a credential struct that derives
/// `Debug` ends up in a log line or an error message eventually, and this is
/// the cheapest way to make that impossible rather than merely unlikely.
///
/// The value is overwritten when it is dropped, so a password does not sit
/// in freed memory after the login it was for. A clone is a second value
/// with its own end.
#[derive(Clone, zeroize::ZeroizeOnDrop)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    /// Crate-visible, not public: the telnet transport needs it to answer a
    /// login prompt, and nothing outside this crate should be able to read a
    /// secret back out at all.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

#[derive(Clone, Debug)]
pub struct Credentials {
    pub username: String,
    pub password: Secret,
    /// Password for `enable`, when the device drops into user mode on login
    /// and the commands we need are privileged.
    pub enable_password: Option<Secret>,
}

impl Credentials {
    /// Every secret in the set, for a redaction that must know them all.
    /// Not for display, not for a log.
    pub fn secrets(&self) -> Vec<String> {
        let mut out = vec![self.password.expose().to_string()];
        if let Some(e) = &self.enable_password {
            out.push(e.expose().to_string());
        }
        out
    }
}

/// A jump server: a host this machine may reach over SSH, through which a
/// device it may not reach is reached by an SSH `direct-tcpip` channel
/// (what OpenSSH's `ProxyJump` opens). Nothing is typed on it: it is asked
/// for a tunnel to the device's address and port, and the device's own
/// SSH session runs inside that tunnel, its host key checked by this
/// client as a direct session's is. Its login is its own, never the
/// device's.
#[derive(Clone, Debug)]
pub struct Bastion {
    pub host: String,
    pub port: u16,
    pub credentials: Credentials,
}

#[derive(Clone, Debug)]
pub struct SshOptions {
    pub port: u16,
    /// How long to wait for a TCP connection. Short: an unreachable device
    /// should fail fast so a crawl keeps moving. The banner and the key
    /// exchange after it have times of their own.
    pub connect_timeout: Duration,
    /// How long a device that took the connection may stay silent before
    /// its banner; one that has begun to answer has as long again for the
    /// key exchange, and never less than [`SIGN_IN_WAIT`].
    pub silent_wait: Duration,
    /// How long to wait for authentication to complete. Long, because a Duo
    /// push waits on a person. Kept separate from `connect_timeout` for
    /// exactly that reason — one is a network fact, the other is human.
    pub auth_timeout: Duration,
    /// How long a device that took the login may take to draw its first
    /// prompt, where that is longer than a command may take. `None` is a
    /// command's own time.
    pub prompt_wait: Option<Duration>,
    /// How long to wait for a command's output to finish arriving.
    pub command_timeout: Duration,
    /// The most one command's output may grow to before the command is
    /// abandoned with `SshError::OutputTooLarge`. A cap in bytes
    /// rather than only in seconds, because a device that streams answers
    /// the timeout with a sixty-second string.
    pub max_output_bytes: usize,
    /// Where the login stream is written, when anybody wants it.
    ///
    /// An out-parameter rather than an option, which is untidy — but it is the
    /// one thing that has to survive a failure, and on a failure the `Device`
    /// is dropped and the error is all that comes back. A crawl hands one of
    /// these in so that a device which never reaches a prompt can be
    /// diagnosed from what it actually sent.
    ///
    /// **The login only, never a command's output** — the boundary
    /// `last_seen_for` already draws. A command's output can hold a
    /// running-config, and on somebody's production switch that is exactly
    /// what must not be written to a file.
    pub login_transcript: Option<Arc<std::sync::Mutex<Vec<u8>>>>,
    /// Where every command's reply is written for support, when the
    /// crawl asked for it. Configurations are skipped inside `record` and
    /// secrets are redacted there; the boundary above still holds for the
    /// debug log, which never sees any of this.
    pub support_capture: Option<Arc<crate::support::SupportCapture>>,
    /// Send no login to an SSH server that says it runs on Windows
    /// ([`crate::windowshost`]): the session ends as
    /// [`SshError::WindowsHost`]. For a discovery; a person's own session
    /// goes where the person says.
    pub refuse_windows: bool,
}

impl Default for SshOptions {
    fn default() -> Self {
        Self {
            port: 22,
            connect_timeout: Duration::from_secs(8),
            silent_wait: sign_in_wait(),
            prompt_wait: Some(sign_in_wait()).filter(|w| *w > SIGN_IN_WAIT),
            auth_timeout: Duration::from_secs(90),
            command_timeout: Duration::from_secs(60),
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            login_transcript: None,
            support_capture: None,
            refuse_windows: false,
        }
    }
}

/// What is happening, for a progress line in the UI.
///
/// `AwaitingSecondFactor` is the one that matters: without it, a Duo push looks
/// exactly like a hung connection, and the user has no reason to look at their
/// phone.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SshProgress {
    Connecting {
        host: String,
    },
    CheckingHostKey {
        host: String,
    },
    Authenticating {
        host: String,
    },
    AwaitingSecondFactor {
        host: String,
        message: String,
    },
    /// Logged in, waiting for the device to draw a prompt.
    ///
    /// Its own state because the two phases fail for entirely different
    /// reasons and used to look identical: a device holding a banner open
    /// reported "Authenticating" for the whole wait, so a login that
    /// had plainly succeeded was indistinguishable from one that had not.
    OpeningShell {
        host: String,
    },
    Ready {
        host: String,
        hostname: String,
    },
    Running {
        host: String,
        command: String,
    },
}

/// What the read of a login is named where a command's name is wanted.
pub(crate) const LOGIN_READ: &str = "<login>";

/// A device that went quiet, said by what it was doing: logging in (the
/// login was taken and no prompt came) is not a command that timed out.
fn timed_out_in_words(host: &str, command: &str, last_seen: &str) -> String {
    if command == LOGIN_READ {
        format!("{host} took the login and showed no command prompt in time{last_seen}")
    } else {
        format!("{host} stopped responding while running `{command}`{last_seen}")
    }
}

/// Text without the "(os error N)" the operating system added, and the
/// numbers that were taken out.
pub fn without_os_codes(text: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut codes = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("(os error ") {
        let tail = &rest[at + "(os error ".len()..];
        let digits = tail.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && tail[digits..].starts_with(')') {
            out.push_str(rest[..at].trim_end());
            codes.push(tail[..digits].to_string());
            rest = &tail[digits + 1..];
        } else {
            out.push_str(&rest[..at + 1]);
            rest = &rest[at + 1..];
        }
    }
    out.push_str(rest);
    (out, codes)
}

/// What asking for the privileged level came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escalated {
    /// The session is at the privileged level, or its platform has no other.
    Privileged,
    /// It is where the login left it: the platform has no `enable`, or no
    /// answer came.
    UserMode,
    /// The device asked for the enable password, and there was none to give.
    Missing,
    /// The device asked for the enable password, was given one, and refused
    /// it.
    Refused,
}

impl Escalated {
    /// Back at a prompt: `asked` whether the device asked for the enable
    /// password on the way, and `password` the one there was to give.
    pub(crate) fn at(enabled: bool, asked: bool, password: Option<&Secret>) -> Self {
        match (enabled, asked) {
            (true, _) => Escalated::Privileged,
            (false, false) => Escalated::UserMode,
            (false, true) if password.is_some_and(|p| !p.expose().is_empty()) => Escalated::Refused,
            (false, true) => Escalated::Missing,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SshError {
    #[error("could not reach {host}:{port}: {source}")]
    Connect {
        host: String,
        port: u16,
        source: std::io::Error,
    },
    #[error("{host} did not answer within {}s", .timeout.as_secs())]
    ConnectTimeout { host: String, timeout: Duration },
    #[error("{0}")]
    HostKeyChanged(String),
    #[error("{host} rejected the credentials")]
    AuthFailed { host: String },
    /// The server takes no login by password: it named the ways it does
    /// take, a password and questions to answer were not among them, and
    /// nothing of the login was sent to it.
    #[error("{host} does not accept a password login: its SSH server offers {offered} only, so the password was not sent")]
    NoPasswordLogin { host: String, offered: String },
    /// The login was taken; the enable password was not, and nothing of the
    /// device could be read without it.
    #[error("{host} took the login and refused the enable password")]
    EnableRefused { host: String },
    /// The login was taken; the device asks for an enable password, none was
    /// given, and nothing of the device could be read without it.
    #[error("{host} took the login and asks for an enable password, and none was given")]
    EnableMissing { host: String },
    #[error("authentication to {host} was not completed within {}s — if this was a Duo push, it was not approved in time", .timeout.as_secs())]
    AuthTimeout { host: String, timeout: Duration },
    #[error("{host} never presented a command prompt; it may not be a device with a CLI")]
    NoPrompt { host: String },
    #[error("{}", timed_out_in_words(.host, .command, .last_seen))]
    CommandTimeout {
        host: String,
        command: String,
        /// What the device had said when we gave up, for the login
        /// read only.
        ///
        /// A prompt that never arrives is otherwise undiagnosable from the
        /// outside: the app says it waited, and the one thing that would
        /// explain why — what the device actually sent — is thrown away. It
        /// is filled in **only while reading the login**, where the buffer is
        /// a banner. A command's output can hold a running-config, and an
        /// error message is the wrong place for one.
        last_seen: String,
    },
    /// The command was abandoned because its output passed
    /// `SshOptions::max_output_bytes`. Nothing of the output is kept in the
    /// error, for the same reason `CommandTimeout` keeps none of a command's.
    #[error("{host} closed the session while answering `{command}`; the {lines} line(s) that arrived are not the whole answer")]
    ClosedMidCommand {
        host: String,
        command: String,
        lines: usize,
    },
    #[error("{host} sent more than {} MB in reply to `{command}` and was still sending; the command was abandoned", .limit / (1024 * 1024))]
    OutputTooLarge {
        host: String,
        command: String,
        limit: usize,
    },
    #[error("{host} was still answering an earlier command that had been given up on; `{command}` was not sent")]
    StillAnswering { host: String, command: String },
    #[error("ssh error talking to {host}: {source}")]
    Protocol {
        host: String,
        #[source]
        source: russh::Error,
    },
    /// The device stopped answering part-way through opening a session:
    /// `what` was not answered within `wait`.
    #[error("{host} did not answer {what} within {}s", .wait.as_secs())]
    Unanswered {
        host: String,
        what: &'static str,
        wait: Duration,
    },
    /// Reaching `host` through another device's own `ssh` did not
    /// land. `reason` is a class, never a quote of either device's output.
    #[error("could not reach {host} through {via}: {reason}")]
    Hop {
        host: String,
        via: String,
        reason: String,
    },
    /// The device's SSH server answered and the key exchange did not
    /// complete: it sent a message the exchange has no place for, or,
    /// asked for a group by a group exchange, offered one outside
    /// [`GROUP_EXCHANGE_BITS`] (a 1024-bit group is the common one).
    /// `again`: the connection was made once more with the group
    /// exchanges left out, and that did not open either. Only an engine's
    /// session says this; any other keeps the protocol's own error.
    #[error(
        "{host} answered SSH but the key exchange did not complete: it sent something the exchange has no place for, or the group it offers for a group exchange is not between {} and {} bits{}",
        GROUP_EXCHANGE_BITS.0,
        GROUP_EXCHANGE_BITS.2,
        said_again(.again)
    )]
    KeyExchange { host: String, again: bool },
    /// A Windows computer, which a discovery does not log in to
    /// ([`crate::windowshost`]). `why`: what says it is one.
    #[error("{host} is a Windows computer ({why}); a discovery does not log in to one, so no login was sent")]
    WindowsHost { host: String, why: &'static str },
    /// A server, which a discovery logs in to only where Servers is ticked
    /// under "Log in to" ([`crate::windowshost::answers_as_server`]).
    /// `why`: what says it is one.
    #[error(
        "{host} is a server ({why}); Servers is not ticked under Log in to, so no login was sent"
    )]
    ServerHost { host: String, why: String },
}

/// Whether an I/O error is the system's resolver saying it found no
/// address for a name. Each system says it its own way. Windows gives the
/// resolver's own error number (`WSAHOST_NOT_FOUND` 11001, `WSATRY_AGAIN`
/// 11002, `WSANO_RECOVERY` 11003, `WSANO_DATA` 11004), with text in the
/// system's language; the others give no number of their own, and the
/// standard library's message begins "failed to lookup address
/// information". `windows` is which of the two this build is for, handed in
/// so that both are tested wherever the tests run.
fn lookup_failed(e: &std::io::Error, windows: bool) -> bool {
    (windows && matches!(e.raw_os_error(), Some(11001..=11004)))
        || e.to_string()
            .contains("failed to lookup address information")
}

/// The end of [`SshError::KeyExchange`]'s sentence.
fn said_again(again: &bool) -> &'static str {
    if *again {
        "; connecting once more without group exchange did not open a session either"
    } else {
        ""
    }
}

impl SshError {
    /// The device took the login and was not at a prompt in time: the
    /// read that timed out was the login's, not a command's.
    pub fn timed_out_logging_in(&self) -> bool {
        matches!(self, SshError::CommandTimeout { command, .. } if command == LOGIN_READ)
    }

    /// The key exchange found no algorithm both sides offer: an SSH server
    /// answered, and the two could not agree on how to talk.
    pub fn no_common_algorithm(&self) -> bool {
        matches!(
            self,
            SshError::Protocol {
                source: russh::Error::NoCommonAlgo { .. },
                ..
            }
        )
    }

    /// The device's SSH server answered and the key exchange did not
    /// complete ([`SshError::KeyExchange`]): no login was sent, and the
    /// device speaks SSH.
    pub fn key_exchange_refused(&self) -> bool {
        matches!(self, SshError::KeyExchange { .. })
    }

    /// No connection was tried at all, because the name given is not one
    /// this computer can find an address for. The lookup fails inside the
    /// connect, so it arrives as an I/O error like any other; see
    /// [`lookup_failed`] for how it is told apart.
    pub fn name_not_found(&self) -> bool {
        let io = match self {
            SshError::Connect { source, .. } => source,
            SshError::Protocol {
                source: russh::Error::IO(source),
                ..
            } => source,
            _ => return false,
        };
        lookup_failed(io, cfg!(windows))
    }

    /// Where the key exchange found no algorithm both sides offer: what
    /// could not be agreed (`key exchange`, `host key`, `cipher`, `MAC`
    /// or `compression`) and the names the device offers for it. Names
    /// only, as the device sent them in clear.
    pub fn device_offers(&self) -> Option<(&'static str, Vec<String>)> {
        let SshError::Protocol {
            source: russh::Error::NoCommonAlgo { kind, theirs, .. },
            ..
        } = self
        else {
            return None;
        };
        let what = match kind {
            russh::AlgorithmKind::Kex => "key exchange",
            russh::AlgorithmKind::Key => "host key",
            russh::AlgorithmKind::Cipher => "cipher",
            russh::AlgorithmKind::Mac => "MAC",
            russh::AlgorithmKind::Compression => "compression",
        };
        // The markers a newer server adds to its key exchange list are not
        // algorithms it offers.
        let names = theirs
            .iter()
            .filter(|n| !n.starts_with("ext-info-") && !n.starts_with("kex-strict-"))
            .cloned()
            .collect();
        Some((what, names))
    }
}

/// An engine's session that did not open ([`Device::open_for_engine`]).
#[derive(Debug)]
pub struct NotOpened {
    pub error: SshError,
    /// The device's own SSH server answered: the two exchanged keys, or
    /// got as far as finding no algorithm in common or a host key that is
    /// not the one remembered. Whatever stopped the session after that, the
    /// device speaks SSH, and its login is not one to send any other way.
    pub ssh_answered: bool,
}

/// Decides whether to trust the key a device presented, and records the answer.
///
/// russh calls this during the handshake, before authentication, which is the
/// only correct place: a password must not be sent to a host whose identity has
/// not been settled.
pub(crate) struct Verifier {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) store: Arc<std::sync::Mutex<HostKeyStore>>,
    /// Set when the key differed, so the connect path can report *why* it was
    /// refused rather than a bare handshake failure.
    pub(crate) rejection: Arc<std::sync::Mutex<Option<String>>>,
    /// The algorithms the key exchange agreed on, once it has.
    pub(crate) negotiated: Arc<std::sync::Mutex<Option<Negotiated>>>,
    /// Set where a server that says it runs on Windows is to be refused,
    /// and true once one was.
    pub(crate) windows: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// The algorithms one SSH key exchange agreed on: names only, nothing
/// secret, for a log line that says what a session runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Negotiated {
    pub kex: String,
    pub host_key: String,
    pub cipher: String,
    pub mac: String,
    /// One of them is offered only by [`network_device_algorithms`], not
    /// by [`modern_device_algorithms`]: the device could not agree on
    /// anything newer.
    pub older: bool,
}

impl Negotiated {
    fn of(names: &russh::Names) -> Negotiated {
        Negotiated {
            kex: names.kex.as_ref().to_string(),
            host_key: names.key.to_string(),
            cipher: names.cipher.as_ref().to_string(),
            mac: names.client_mac.as_ref().to_string(),
            older: offered_only_as_older(
                &names.kex,
                &names.key,
                &names.cipher,
                &[names.client_mac, names.server_mac],
            ),
        }
    }
}

/// Whether one of the algorithms a key exchange agreed on is offered only
/// by [`network_device_algorithms`]: the key exchange, the kind of host
/// key, the cipher, or a MAC of either direction.
fn offered_only_as_older(
    kex: &kex::Name,
    host_key: &russh::keys::Algorithm,
    cipher: &cipher::Name,
    macs: &[mac::Name],
) -> bool {
    let modern = modern_device_algorithms();
    // `none` is the MAC of a cipher that carries its own integrity.
    let modern_mac = |m: &mac::Name| *m == mac::NONE || modern.mac.contains(m);
    !modern.kex.contains(kex)
        || !modern.key.contains(host_key)
        || !modern.cipher.contains(cipher)
        || !macs.iter().all(modern_mac)
}

impl std::fmt::Display for Negotiated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "key exchange {}, host key {}, cipher {}, MAC {}",
            self.kex, self.host_key, self.cipher, self.mac
        )?;
        if self.older {
            write!(f, " (older algorithms)")?;
        }
        Ok(())
    }
}

impl client::Handler for Verifier {
    type Error = russh::Error;

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        // Before any login: the connection ends here.
        if let Some(refused) = &self.windows {
            if crate::windowshost::says_windows(session.remote_sshid()) {
                refused.store(true, std::sync::atomic::Ordering::SeqCst);
                return Err(russh::Error::UnknownKey);
            }
        }
        if let Ok(mut n) = self.negotiated.lock() {
            *n = Some(Negotiated::of(names));
        }
        Ok(())
    }

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            // A certificate-based host identity is a different trust model and
            // this store cannot express it. Refusing is honest.
            *self.rejection.lock().unwrap() = Some(format!(
                "{} presented a host certificate rather than a key, which Corelens cannot verify",
                self.host
            ));
            return Ok(false);
        };
        let fingerprint = key.key_data().fingerprint(HashAlg::Sha256).to_string();

        let mut store = self.store.lock().unwrap();
        match store.check(&self.host, self.port, &fingerprint) {
            HostKeyVerdict::Known => Ok(true),
            HostKeyVerdict::New => match store.meet(&self.host, self.port, &fingerprint) {
                Ok(()) => Ok(true),
                Err(why) => {
                    *self.rejection.lock().unwrap() = Some(why);
                    Ok(false)
                }
            },
            HostKeyVerdict::Changed { remembered } => {
                *self.rejection.lock().unwrap() = Some(changed_key_message(
                    &self.host,
                    self.port,
                    &remembered,
                    &fingerprint,
                ));
                Ok(false)
            }
        }
    }
}

/// The group sizes, in bits, a group exchange asks a device for: the
/// smallest accepted, the one asked for, the largest accepted.
///
/// russh's own are 3072, 8192 and 8192: a device whose largest group is
/// 2048 bits is then refused, and one that has larger is asked for an
/// 8192-bit group, which a small control-plane processor takes a long time
/// over. A group under 2048 bits stays refused.
pub const GROUP_EXCHANGE_BITS: (usize, usize, usize) = (2048, 4096, 8192);

/// [`GROUP_EXCHANGE_BITS`] as the connection is given them.
fn group_exchange_sizes() -> client::GexParams {
    let (min, preferred, max) = GROUP_EXCHANGE_BITS;
    // The sizes are in order and the smallest is the least russh takes;
    // were that ever to change, its own sizes are the ones to fall back on.
    client::GexParams::new(min, preferred, max).unwrap_or_default()
}

/// What every SSH session offers for the key exchange, in order: the
/// modern curves, NIST ECDH, the fixed groups a device computes quickly,
/// and only then a group exchange and the largest fixed groups.
///
/// The order is the client's, and the first name the device also offers
/// is the one used. A device with no curve25519 that offers NIST ECDH or
/// group 14 beside a group exchange therefore uses one of those, and is
/// not asked to find a large group first.
///
/// NIST ECDH is not among russh's defaults, but it is not an older
/// algorithm: a hardened IOS-XE box is often locked to exactly
/// `ecdh-sha2-nistp521 ecdh-sha2-nistp384` — the lab 9300 refused every
/// default offer with "No common Kex algorithm".
///
/// Whatever russh's own list holds beyond these is kept, after them: the
/// markers that ask for strict key exchange and the extension list, and
/// any name a later russh adds.
pub fn modern_device_algorithms() -> Preferred {
    let mut kex: Vec<kex::Name> = vec![
        kex::MLKEM768X25519_SHA256,
        kex::CURVE25519,
        kex::CURVE25519_PRE_RFC_8731,
        kex::ECDH_SHA2_NISTP256,
        kex::ECDH_SHA2_NISTP384,
        kex::ECDH_SHA2_NISTP521,
        kex::DH_G16_SHA512,
        kex::DH_G14_SHA256,
        kex::DH_GEX_SHA256,
        kex::DH_G15_SHA512,
        kex::DH_G17_SHA512,
        kex::DH_G18_SHA512,
    ];
    for name in Preferred::DEFAULT.kex.iter() {
        if !kex.contains(name) {
            kex.push(*name);
        }
    }
    Preferred {
        kex: kex.into(),
        ..Preferred::DEFAULT
    }
}

/// Algorithm preferences that can actually reach network equipment.
///
/// russh's defaults are what a modern SSH client should offer, and a great deal
/// of network gear cannot meet them. A Catalyst running a current IOS image
/// offers `diffie-hellman-group14-sha1` and `diffie-hellman-group-exchange-sha1`
/// and nothing else, so a client with only SHA-2 key exchange fails the
/// handshake before it ever sees a password prompt — which is exactly what
/// happened the first time this was pointed at a real switch.
///
/// The legacy algorithms are appended **after** the modern ones rather than
/// replacing them. SSH negotiation picks the client's first choice the server
/// also supports, so a modern device still negotiates modern algorithms and
/// nothing is weakened for equipment that can do better; the old names are only
/// reached when the alternative is not connecting at all.
///
/// This is a deliberate trade, and worth being clear about: talking to a switch
/// that only speaks SHA-1 means using SHA-1. The honest options are to support
/// it or to not manage the device.
///
/// The same holds for the two that come last of all: a DSA host key
/// (`ssh-dss`), which some old switches have and no other, and `3des-cbc`,
/// the only cipher of some very old images. Each is chosen only by a device
/// that offers nothing else for it.
pub fn network_device_algorithms() -> Preferred {
    let mut kex: Vec<kex::Name> = modern_device_algorithms().kex.to_vec();
    kex.extend([kex::DH_G14_SHA1, kex::DH_GEX_SHA1]);
    // An old switch that offers nothing else. A 1024-bit group, so
    // it is the very last resort — anything better that both sides speak wins.
    kex.push(kex::DH_G1_SHA1);

    let mut key: Vec<russh::keys::Algorithm> = Preferred::DEFAULT.key.to_vec();
    key.push(russh::keys::Algorithm::Dsa);

    let mut cipher: Vec<cipher::Name> = Preferred::DEFAULT.cipher.to_vec();
    cipher.extend([
        cipher::AES_256_CBC,
        cipher::AES_192_CBC,
        cipher::AES_128_CBC,
        cipher::TRIPLE_DES_CBC,
    ]);

    let mut mac: Vec<mac::Name> = Preferred::DEFAULT.mac.to_vec();
    // The truncated one last: it is only ever chosen by a device that offers
    // nothing else.
    mac.extend([mac::HMAC_SHA1_ETM, mac::HMAC_SHA1, mac::HMAC_SHA1_96]);

    Preferred {
        kex: kex.into(),
        key: key.into(),
        cipher: cipher.into(),
        mac: mac.into(),
        ..Preferred::DEFAULT
    }
}

/// `preferred` with the group exchanges left out of its key exchanges: what
/// a second connection offers a device whose group was refused, so that a
/// fixed group both sides have is the one used.
fn without_group_exchange(mut preferred: Preferred) -> Preferred {
    let kex: Vec<kex::Name> = preferred
        .kex
        .iter()
        .copied()
        .filter(|k| *k != kex::DH_GEX_SHA256 && *k != kex::DH_GEX_SHA1)
        .collect();
    preferred.kex = kex.into();
    preferred
}

/// The connection settings of a session: `quiet_limit` is how long nothing
/// may arrive before the connection is closed (never, for a person's), and
/// `keepalive` whether and how often the device is asked if it is there.
fn session_config(
    preferred: Preferred,
    quiet_limit: Option<Duration>,
    keepalive: Option<Keepalive>,
) -> client::Config {
    client::Config {
        inactivity_timeout: quiet_limit,
        keepalive_interval: keepalive.map(|k| k.interval),
        keepalive_max: keepalive.map_or(0, |k| k.max_unanswered.max(1)),
        preferred,
        gex: group_exchange_sizes(),
        ..Default::default()
    }
}

/// What [`Device::next_bytes`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    /// Bytes the device sent, as they came.
    Data(Vec<u8>),
    /// Nothing arrived in the time given.
    Quiet,
    /// The device closed the channel.
    Closed,
}

/// Where a shell's channel messages come from: the session's channel, or
/// a test's script of them.
trait Messages {
    fn next_message(&mut self) -> impl std::future::Future<Output = Option<ChannelMsg>> + Send;
}

impl Messages for russh::Channel<client::Msg> {
    fn next_message(&mut self) -> impl std::future::Future<Output = Option<ChannelMsg>> + Send {
        self.wait()
    }
}

/// The next data `messages` carries, waiting at most `wait` for it.
/// Messages that carry none (a window adjusted, a reply to a request) are
/// stepped over, within the same wait: they do not start it again.
async fn next_data<M: Messages>(wait: Duration, messages: &mut M) -> Received {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        match tokio::time::timeout_at(deadline, messages.next_message()).await {
            Err(_) => return Received::Quiet,
            Ok(None) | Ok(Some(ChannelMsg::Eof | ChannelMsg::Close)) => return Received::Closed,
            Ok(Some(ChannelMsg::Data { ref data } | ChannelMsg::ExtendedData { ref data, .. })) => {
                return Received::Data(data.to_vec())
            }
            Ok(Some(_)) => continue,
        }
    }
}

/// The question a device asks for the user name in its shell once it has
/// taken an SSH login, in lower case: a Cisco AireOS wireless controller
/// answers any SSH login and draws `User:`, then `Password:`.
const SHELL_LOGIN_USER: &str = "user:";

/// The login a device may ask for again in its shell while its login is
/// read, and how far that has got.
struct ShellLogin {
    username: String,
    password: Secret,
    /// Where the line the user name was typed on starts, in what arrived.
    user_at: Option<usize>,
    password_sent: bool,
}

/// What a connection is opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Login {
    /// A capture: the prompt read and paging turned off.
    Capture,
    /// A person at a keyboard: as a capture, never closed for being quiet.
    Person,
    /// Logged in with a terminal, and nothing read or typed.
    Bare,
}

/// An open session on a device.
pub struct Device {
    host: String,
    handle: client::Handle<Verifier>,
    channel: russh::Channel<client::Msg>,
    options: SshOptions,
    /// The prompt this device draws, learned at login and used to know when a
    /// command has finished.
    pub prompt: Prompt,
    /// Where each chunk of a command's output goes as it arrives,
    /// for a caller that shows it live — a traceroute's hops.
    watch: Option<mpsc::UnboundedSender<String>>,
    /// What a command had printed when it timed out, or when the device
    /// closed the session on it.
    partial: String,
    /// The prompt the last command ended at: after a command that changes
    /// it, this is the session's own as much as the one at login.
    last_prompt: Option<Prompt>,
    /// Questions the current command is expected to ask, and the reply
    /// to each (`run_answering`); empty otherwise.
    answers: Vec<(String, Vec<u8>)>,
    /// A command was given up on, for time or for size, and the device may
    /// still be writing its answer: nothing is sent until that has ended.
    out_of_step: bool,
    /// What [`Device::connect`] sent on its own once logged in, each with
    /// what came back (or why nothing did), in order.
    sent_at_login: Vec<(String, Result<String, String>)>,
    /// The algorithms the key exchange agreed on.
    negotiated: Option<Negotiated>,
    /// What the device sent before it answered the shell request, for the
    /// first [`Device::next_bytes`].
    early: Vec<u8>,
    /// What a hop's landing device had put on the screen when its prompt
    /// was recognised: its notice and that prompt, which it does not draw
    /// again by itself. For whoever is handed the session
    /// ([`Device::into_shell`]).
    landed_on: String,
    /// The jump server's connection the session's tunnel runs in, when it
    /// was reached through one: held for as long as the session is, and
    /// closed after it.
    jump: Option<client::Handle<Verifier>>,
    /// The login to answer a shell's own login with while the login is
    /// read ([`Device::answer_shell_login`]); none once it has been.
    shell_login: Option<ShellLogin>,
    /// The keys remembered, which a hop's next device is held to as well.
    host_keys: Arc<std::sync::Mutex<HostKeyStore>>,
}

/// How an engine that drives the conversation itself opens a session
/// ([`Device::open_for_engine`]).
#[derive(Debug, Clone)]
pub struct Handshake {
    /// Offer the older algorithms [`network_device_algorithms`] adds after
    /// the modern ones. Only for a device a person allowed them for: without
    /// it only [`modern_device_algorithms`] are offered, and a device that
    /// knows nothing newer is not reached.
    pub legacy: bool,
    /// How long the device may take, once the TCP connection is up, to
    /// send its SSH banner and finish the key exchange; and, after the
    /// login, to grant the session channel and to answer the terminal and
    /// shell requests. A device's management plane can take well over the
    /// connect timeout to send its banner; one that answers the handshake
    /// and then nothing is given up on after this, never waited on forever.
    pub patience: Duration,
    /// How often the session asks the device whether it is still there
    /// when nothing has arrived, and how many unanswered asks end it, as
    /// OpenSSH's `ServerAliveInterval` and `ServerAliveCountMax` do. A
    /// firewall between sees traffic while a long command prints nothing,
    /// and a connection that takes no more writes is found by the first
    /// ask it cannot take. `None` asks nothing.
    pub keepalive: Option<Keepalive>,
    /// The notices a device may put as a question at the SSH login itself,
    /// before any shell, and what each is answered with: a firewall that
    /// has its login banner accepted there. One for a session that knows
    /// what the device is; every one known for a session that is opened
    /// to find that out. Empty answers no such question.
    pub banners: Vec<BannerAnswer>,
}

/// A question asked at the SSH login, outside the shell, and the answer to
/// it ([`Handshake::banners`]). The answer is no secret. It is given only
/// to a keyboard-interactive prompt that holds `prompt`, and such a prompt
/// is never given the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BannerAnswer {
    /// Text the prompt holds, whatever the case of its letters.
    pub prompt: String,
    /// What the prompt is answered with.
    pub answer: String,
}

/// SSH keepalives for an engine's session: [`Handshake::keepalive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keepalive {
    /// How long with nothing from the device before it is asked.
    pub interval: Duration,
    /// How many asks in a row may go unanswered; the next ends the session.
    pub max_unanswered: usize,
}

impl Keepalive {
    /// Every thirty seconds of silence, ten unanswered allowed.
    ///
    /// An ask is a global request the device may not know; it should say
    /// so, and some say nothing. With few asks allowed, such a device lost
    /// its session whenever a command printed nothing for a minute, and a
    /// heavy command may be silent for two. Ten asks half a minute apart
    /// outlast [`ENGINE_QUIET_LIMIT`], so asks that go unanswered never end
    /// a session before the connection's own limit on silence does, and a
    /// command's own wait finds a dead connection long before either.
    pub const ENGINE: Keepalive = Keepalive {
        interval: Duration::from_secs(30),
        max_unanswered: 10,
    };

    /// How long a device that answers no ask, and sends nothing else, is
    /// waited on before the unanswered asks end the session: the ask after
    /// the last one allowed is the one that ends it.
    pub fn silence_allowed(&self) -> Duration {
        let asks = u32::try_from(self.max_unanswered.max(1)).unwrap_or(u32::MAX);
        self.interval.saturating_mul(asks.saturating_add(1))
    }
}

/// How long nothing at all may arrive on a session nobody is typing in
/// before its connection is closed.
pub const ENGINE_QUIET_LIMIT: Duration = Duration::from_secs(300);

impl Device {
    /// Connects, authenticates, takes a terminal and turns paging off.
    ///
    /// `progress` receives status as it goes; it is how the UI says "waiting
    /// for Duo" instead of appearing to hang.
    pub async fn connect(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
        progress: Option<mpsc::Sender<SshProgress>>,
    ) -> Result<Self, SshError> {
        Self::connect_as(
            host,
            credentials,
            options,
            store,
            progress,
            Login::Capture,
            None,
            None,
            None,
        )
        .await
    }

    /// Connects, checks the host key against `store` before any credential
    /// is sent, authenticates and takes a terminal, and then stops: nothing
    /// is read and nothing is typed. The prompt, paging and privilege are
    /// the caller's, through [`Device::send_bytes`] and
    /// [`Device::next_bytes`]. `prompt` stays empty.
    pub async fn connect_bare(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
    ) -> Result<Self, SshError> {
        Self::connect_as(
            host,
            credentials,
            options,
            store,
            None,
            Login::Bare,
            None,
            None,
            None,
        )
        .await
    }

    /// [`Device::connect`] for a device that may ask for the user name and
    /// the password again in its shell once the SSH login is taken, as a
    /// Cisco AireOS wireless controller does (`User:`, then `Password:`).
    /// Each is typed only when its question is drawn, the password never
    /// before the user name was asked for; a device that draws its prompt
    /// instead asked for nothing. `User:` drawn again after the password is
    /// a refused login ([`SshError::AuthFailed`]). Then paging is turned
    /// off as `connect` does.
    pub async fn connect_answering_shell_login(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
    ) -> Result<Self, SshError> {
        if credentials.username.chars().any(char::is_control) {
            return Err(SshError::AuthFailed {
                host: host.to_string(),
            });
        }
        let mut device = Self::connect_bare(host, credentials, options, store).await?;
        let deadline = tokio::time::Instant::now() + device.options.command_timeout;
        let mut seen = String::new();
        let (mut user_sent, mut password_sent) = (false, false);
        let prompt = loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                device.close().await;
                return Err(SshError::NoPrompt {
                    host: host.to_string(),
                });
            }
            match device.next_bytes(left).await {
                Received::Data(d) => seen.push_str(&String::from_utf8_lossy(&d)),
                Received::Quiet => continue,
                Received::Closed => {
                    return Err(SshError::NoPrompt {
                        host: host.to_string(),
                    })
                }
            }
            let tail = crate::cli::visible_text(seen.rsplit('\n').next().unwrap_or(""));
            let tail = tail.trim();
            let lower = tail.to_ascii_lowercase();
            if lower.ends_with("user:") {
                if password_sent {
                    device.close().await;
                    return Err(SshError::AuthFailed {
                        host: host.to_string(),
                    });
                }
                device
                    .send_bytes(format!("{}\r", credentials.username).as_bytes())
                    .await?;
                user_sent = true;
                seen.clear();
            } else if user_sent && !password_sent && waits_for_password(tail) {
                device
                    .send_bytes(format!("{}\r", credentials.password.expose()).as_bytes())
                    .await?;
                password_sent = true;
                seen.clear();
            } else if let Some(p) = crate::cli::prompt_from_line(tail) {
                break p;
            }
        };
        crate::say!(
            crate::debuglog::Area::Ssh,
            "{host}: prompt {:?}{}",
            prompt.text,
            if user_sent {
                ", after a login in the shell"
            } else {
                ""
            }
        );
        device.prompt = prompt;
        device.sent_at_login = device.turn_paging_off().await;
        Ok(device)
    }

    /// [`Device::connect_bare`] for a session engine, with the algorithms
    /// and the patience of `handshake`: the TCP connection within
    /// `connect_timeout`, the banner and the key exchange within
    /// `handshake.patience`, the host key checked against `store` before
    /// any credential is sent, the login within `auth_timeout`, then the
    /// channel and the shell each within `handshake.patience`. Nothing is
    /// read past the shell's answer and nothing is typed.
    ///
    /// Through the jump server `bastion` it opens as
    /// [`Device::connect_engine_through`]. A session that did not open
    /// says whether the device's own SSH server had answered
    /// ([`NotOpened::ssh_answered`]); a jump server that answered is not
    /// the device answering.
    pub async fn open_for_engine(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
        handshake: &Handshake,
        bastion: Option<&Bastion>,
    ) -> Result<Self, Box<NotOpened>> {
        let answered = std::sync::atomic::AtomicBool::new(false);
        Self::connect_as(
            host,
            credentials,
            options,
            store,
            None,
            Login::Bare,
            Some(handshake),
            bastion,
            Some(&answered),
        )
        .await
        .map_err(|error| {
            Box::new(NotOpened {
                error,
                ssh_answered: answered.load(std::sync::atomic::Ordering::SeqCst),
            })
        })
    }

    /// [`Device::open_for_engine`] to a device this machine does not reach
    /// itself, through the jump server `bastion`: the jump server's host
    /// key checked against `store` before its own login is sent, then a
    /// `direct-tcpip` channel to `host` on `options.port`, and inside it
    /// the device's session as `open_for_engine` opens one, the device's
    /// host key checked against `store` under its own address before any
    /// of `credentials` is sent. Nothing is typed on the jump server.
    ///
    /// The jump server's key changed is [`SshError::HostKeyChanged`]
    /// naming it; anything else that keeps the tunnel from opening (no
    /// answer, its login refused, the tunnel refused) is [`SshError::Hop`]
    /// naming the device and the jump server, so a caller never takes the
    /// jump server's refusal for the device's.
    pub async fn connect_engine_through(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
        handshake: &Handshake,
        bastion: &Bastion,
    ) -> Result<Self, SshError> {
        Self::open_for_engine(host, credentials, options, store, handshake, Some(bastion))
            .await
            .map_err(|refused| refused.error)
    }

    /// The algorithms the key exchange agreed on.
    pub fn negotiated(&self) -> Option<&Negotiated> {
        self.negotiated.as_ref()
    }

    /// Connects, checks the host key against `store` before any credential
    /// is sent, and authenticates. No channel is opened: what the
    /// connection is used for is the caller's.
    #[allow(clippy::too_many_arguments)] // one connection, every part of it
    async fn authenticated(
        host: &str,
        credentials: &Credentials,
        options: &SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
        progress: &Option<mpsc::Sender<SshProgress>>,
        for_person: bool,
        handshake: Option<&Handshake>,
        through: Option<&Bastion>,
        answered: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<
        (
            client::Handle<Verifier>,
            Option<client::Handle<Verifier>>,
            Option<Negotiated>,
        ),
        SshError,
    > {
        // The device's own SSH server answered: said once, and true of
        // everything that goes wrong after it.
        let ssh_answered = || {
            if let Some(a) = answered {
                a.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        };
        let say = |p: SshProgress| {
            if let Some(tx) = &progress {
                let _ = tx.try_send(p);
            }
        };

        // Never the login's user name: which login it is, where the job
        // knows, is said by its place and kind (`say_login_offered`).
        crate::say!(
            crate::debuglog::Area::Ssh,
            "{host}:{} connecting",
            options.port,
        );
        say(SshProgress::Connecting {
            host: host.to_string(),
        });

        let rejection = Arc::new(std::sync::Mutex::new(None));
        let jump_store = Arc::clone(&store);
        let negotiated: Arc<std::sync::Mutex<Option<Negotiated>>> = Default::default();
        let windows = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // One for each connection made: the handshake takes it.
        let verifier = || Verifier {
            host: host.to_string(),
            port: options.port,
            store: Arc::clone(&store),
            rejection: Arc::clone(&rejection),
            negotiated: Arc::clone(&negotiated),
            windows: options.refuse_windows.then(|| Arc::clone(&windows)),
        };

        // An engine's session offers the older algorithms only where a
        // person allowed them; every other session offers them last.
        let preferred = match handshake {
            Some(h) if !h.legacy => modern_device_algorithms(),
            _ => network_device_algorithms(),
        };
        // A person leaves a session open while they think; any other is
        // closed after five minutes of nothing. Only an engine's session
        // asks the device whether it is still there; the crawler's
        // sessions are as they were.
        let config_of = |preferred: Preferred| {
            Arc::new(session_config(
                preferred,
                (!for_person).then_some(ENGINE_QUIET_LIMIT),
                handshake.filter(|_| !for_person).and_then(|h| h.keepalive),
            ))
        };
        let config = config_of(preferred.clone());

        say(SshProgress::CheckingHostKey {
            host: host.to_string(),
        });

        let mut jump = None;
        let connected = match (through, handshake) {
            (None, None) => {
                handshaken(
                    host,
                    options.port,
                    (options.connect_timeout, options.silent_wait),
                    config,
                    verifier(),
                )
                .await?
            }
            _ => {
                // The TCP connection within the connect timeout; the banner
                // and the key exchange within the handshake's patience,
                // down the tunnel as on a direct connection.
                let wait = handshake.map_or(options.connect_timeout, |h| h.patience);
                if let Some(bastion) = through {
                    jump = Some(
                        open_jump(
                            host,
                            options,
                            bastion,
                            jump_store,
                            Arc::clone(&config),
                            wait,
                            &say,
                        )
                        .await?,
                    );
                }
                let tunnel = jump.as_ref().zip(through.map(|b| b.host.as_str()));
                let first = key_exchange(host, options, tunnel, config, verifier(), wait).await?;
                match first {
                    // The key exchange started and did not complete, and
                    // not for a host key that was refused. Where a person
                    // allowed the older algorithms the device is connected
                    // to once more with the group exchanges left out: a
                    // group it offered that is too small is the usual
                    // reason, and a fixed group both sides have is then
                    // the one used. Once, and never for anything else.
                    Err(russh::Error::KexInit)
                        if handshake.is_some() && rejection.lock().unwrap().is_none() =>
                    {
                        ssh_answered();
                        if !handshake.is_some_and(|h| h.legacy) {
                            crate::say!(
                                crate::debuglog::Area::Ssh,
                                "{host}: the key exchange did not complete",
                            );
                            return Err(SshError::KeyExchange {
                                host: host.to_string(),
                                again: false,
                            });
                        }
                        crate::say!(
                            crate::debuglog::Area::Ssh,
                            "{host}: the key exchange did not complete; connecting once more without group exchange",
                        );
                        let config = config_of(without_group_exchange(preferred));
                        let second =
                            key_exchange(host, options, tunnel, config, verifier(), wait).await;
                        match second {
                            Ok(Ok(handle)) => Ok(handle),
                            _ => {
                                if let Some(why) = rejection.lock().unwrap().take() {
                                    return Err(SshError::HostKeyChanged(why));
                                }
                                crate::say!(
                                    crate::debuglog::Area::Ssh,
                                    "{host}: no session without group exchange either",
                                );
                                return Err(SshError::KeyExchange {
                                    host: host.to_string(),
                                    again: true,
                                });
                            }
                        }
                    }
                    other => other,
                }
            }
        };
        let mut handle = match connected {
            Err(_) if windows.load(std::sync::atomic::Ordering::SeqCst) => {
                ssh_answered();
                return Err(SshError::WindowsHost {
                    host: host.to_string(),
                    why: "its SSH server says so",
                });
            }
            Err(e) => {
                // A refused key surfaces from russh as a generic handshake
                // failure, so the specific reason is carried out of the
                // verifier rather than lost.
                if let Some(why) = rejection.lock().unwrap().take() {
                    ssh_answered();
                    return Err(SshError::HostKeyChanged(why));
                }
                let e = not_connected(host, options.port, e);
                if e.no_common_algorithm() {
                    ssh_answered();
                }
                return Err(e);
            }
            Ok(h) => h,
        };
        ssh_answered();

        crate::say!(crate::debuglog::Area::Ssh, "{host}: host key accepted");
        say(SshProgress::Authenticating {
            host: host.to_string(),
        });
        let banners = handshake.map(|h| h.banners.as_slice()).unwrap_or_default();
        let auth = authenticate_answering(&mut handle, host, credentials, &say, banners);
        match timeout(options.auth_timeout, auth).await {
            Err(_) => {
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{host}: authentication not completed within {}s",
                    options.auth_timeout.as_secs(),
                );
                return Err(SshError::AuthTimeout {
                    host: host.to_string(),
                    timeout: options.auth_timeout,
                });
            }
            Ok(result) => {
                if let Err(e) = &result {
                    crate::say!(
                        crate::debuglog::Area::Ssh,
                        "{host}: authentication refused — {e}"
                    );
                }
                result?
            }
        }
        crate::say!(crate::debuglog::Area::Ssh, "{host}: authenticated");

        let negotiated = negotiated.lock().ok().and_then(|n| n.clone());
        if let Some(n) = &negotiated {
            crate::say!(crate::debuglog::Area::Ssh, "{host}: {n}");
        }
        Ok((handle, jump, negotiated))
    }

    /// `connect`, for a capture, for a person or bare. A session that is
    /// going to be handed to somebody at a keyboard (`Login::Person`) is not
    /// closed for being quiet — a person leaves a session open while they
    /// think — and asks for the terminal type a terminal emulator draws, as
    /// [`Shell::open`] does.
    #[allow(clippy::too_many_arguments)] // one connection, every part of it
    async fn connect_as(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
        progress: Option<mpsc::Sender<SshProgress>>,
        login: Login,
        handshake: Option<&Handshake>,
        through: Option<&Bastion>,
        answered: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Self, SshError> {
        let for_person = login == Login::Person;
        let hop_keys = Arc::clone(&store);
        let (handle, jump, negotiated) = Self::authenticated(
            host,
            credentials,
            &options,
            store,
            &progress,
            for_person,
            handshake,
            through,
            answered,
        )
        .await?;
        let say = |p: SshProgress| {
            if let Some(tx) = &progress {
                let _ = tx.try_send(p);
            }
        };

        let open = handle.channel_open_session();
        let opened = match handshake {
            None => open.await,
            Some(h) => match timeout(h.patience, open).await {
                Err(_) => {
                    return Err(SshError::Unanswered {
                        host: host.to_string(),
                        what: "the request for a session channel",
                        wait: h.patience,
                    })
                }
                Ok(r) => r,
            },
        };
        let mut channel = opened.map_err(|e| SshError::Protocol {
            host: host.to_string(),
            source: e,
        })?;

        // A terminal wide enough that the device does not wrap its own output,
        // and tall enough that `terminal length 0` is not the only thing
        // standing between us and a paged capture. A device may also
        // ask how big it is, and the answer has to be this same size.
        channel
            .request_pty(
                true,
                if for_person {
                    "xterm-256color"
                } else {
                    "vt100"
                },
                PTY_COLS.into(),
                PTY_ROWS.into(),
                0,
                0,
                &[],
            )
            .await
            .map_err(|e| SshError::Protocol {
                host: host.to_string(),
                source: e,
            })?;
        channel
            .request_shell(true)
            .await
            .map_err(|e| SshError::Protocol {
                host: host.to_string(),
                source: e,
            })?;

        // The terminal's and the shell's answers, within the patience: a
        // device that granted the channel and then said nothing would
        // otherwise be read from until a prompt that never comes.
        let mut early = Vec::new();
        if let Some(h) = handshake {
            let deadline = tokio::time::Instant::now() + h.patience;
            let mut answers = 0;
            while answers < 2 {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                match timeout(left, channel.wait()).await {
                    Err(_) => {
                        return Err(SshError::Unanswered {
                            host: host.to_string(),
                            what: "the shell request",
                            wait: h.patience,
                        })
                    }
                    Ok(None) | Ok(Some(ChannelMsg::Eof | ChannelMsg::Close)) => {
                        return Err(SshError::Unanswered {
                            host: host.to_string(),
                            what: "the shell request (the channel closed)",
                            wait: h.patience,
                        })
                    }
                    Ok(Some(ChannelMsg::Success)) => answers += 1,
                    // A terminal refused is not fatal; a shell refused is.
                    Ok(Some(ChannelMsg::Failure)) if answers == 0 => answers += 1,
                    Ok(Some(ChannelMsg::Failure)) => {
                        return Err(SshError::Unanswered {
                            host: host.to_string(),
                            what: "the shell request (it was refused)",
                            wait: h.patience,
                        })
                    }
                    Ok(Some(
                        ChannelMsg::Data { ref data } | ChannelMsg::ExtendedData { ref data, .. },
                    )) => early.extend_from_slice(data),
                    Ok(Some(_)) => {}
                }
            }
        }

        let mut device = Device {
            host: host.to_string(),
            handle,
            channel,
            options,
            // Replaced immediately below; a shell has no prompt until it draws
            // one.
            prompt: Prompt {
                text: String::new(),
                hostname: String::new(),
                enabled: false,
            },
            watch: None,
            partial: String::new(),
            out_of_step: false,
            last_prompt: None,
            answers: Vec::new(),
            sent_at_login: Vec::new(),
            negotiated,
            early,
            landed_on: String::new(),
            jump,
            shell_login: None,
            host_keys: hop_keys,
        };

        if login == Login::Bare {
            crate::say!(
                crate::debuglog::Area::Ssh,
                "{host}: shell open on a {PTY_COLS}x{PTY_ROWS} vt100"
            );
            return Ok(device);
        }
        crate::say!(
            crate::debuglog::Area::Ssh,
            "{host}: shell open on a {PTY_COLS}x{PTY_ROWS} vt100, waiting for a prompt",
        );
        say(SshProgress::OpeningShell {
            host: host.to_string(),
        });
        // A device that asks for the login again in its shell is answered
        // with the one its SSH server has just taken.
        device.shell_login = Some(ShellLogin {
            username: credentials.username.clone(),
            password: credentials.password.clone(),
            user_at: None,
            password_sent: false,
        });
        let read = device.read_until_prompt(None).await;
        device.shell_login = None;
        device.prompt = match read {
            Ok(p) => {
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{host}: prompt {:?}, {}",
                    p.text,
                    if p.enabled {
                        "privileged"
                    } else {
                        "unprivileged"
                    },
                );
                p
            }
            Err(e) => {
                crate::say!(crate::debuglog::Area::Ssh, "{host}: no prompt — {e}");
                return Err(e);
            }
        };
        say(SshProgress::Ready {
            host: host.to_string(),
            hostname: device.prompt.hostname.clone(),
        });

        // Turn paging off. Failure is not fatal — some accounts cannot set it —
        // because strip_paging can still clean up after it.
        device.sent_at_login = device.turn_paging_off().await;

        Ok(device)
    }

    /// Sends what turns paging off, one command at a time for as long as
    /// [`next_paging_command`] names one, and gives back each with its
    /// reply or why there was none.
    async fn turn_paging_off(&mut self) -> Vec<(String, Result<String, String>)> {
        let mut sent: Vec<(String, Result<String, String>)> = Vec::new();
        while let Some(command) = next_paging_command(&self.prompt, &sent) {
            if let Some((refused, _)) = sent.last() {
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{}: `{refused}` was refused; trying `{command}`",
                    self.host,
                );
            }
            let reply = self.run(command).await;
            sent.push((command.to_string(), reply.map_err(|e| e.to_string())));
        }
        if sent.is_empty() {
            crate::say!(
                crate::debuglog::Area::Ssh,
                "{}: the prompt is FortiOS's, which has no command to turn paging off; each page is answered instead",
                self.host,
            );
        }
        sent
    }

    /// What the login sent on its own once logged in (paging turned off),
    /// each command with its reply or why there was none, in order: for a
    /// caller that keeps a record of every command a session sends.
    pub fn sent_at_login(&self) -> &[(String, Result<String, String>)] {
        &self.sent_at_login
    }

    /// Writes `bytes` to the shell, giving up after [`WRITE_WAIT`] when the
    /// connection takes nothing: every write to a device goes through here.
    async fn put(&mut self, bytes: &[u8], host: String) -> Result<(), SshError> {
        match timeout(WRITE_WAIT, self.channel.data(bytes)).await {
            Ok(sent) => sent.map_err(|e| SshError::Protocol { host, source: e }),
            Err(_) => Err(SshError::Unanswered {
                host,
                what: "what was written to it",
                wait: WRITE_WAIT,
            }),
        }
    }

    /// Writes `bytes` to the shell as they are, for a caller that drives
    /// the conversation itself (a session opened with
    /// [`Device::connect_bare`]). Nothing is logged: the bytes may be a
    /// secret.
    pub async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        self.put(bytes, self.host.clone()).await
    }

    /// The next bytes the device sends, waiting at most `wait` for them.
    /// Nothing is logged and nothing is answered: what arrives is the
    /// caller's to read.
    pub async fn next_bytes(&mut self, wait: Duration) -> Received {
        if !self.early.is_empty() {
            return Received::Data(std::mem::take(&mut self.early));
        }
        next_data(wait, &mut self.channel).await
    }

    /// Runs one command and returns its output, with the echo and the trailing
    /// prompt removed.
    pub async fn run(&mut self, command: &str) -> Result<String, SshError> {
        self.back_in_step(command).await?;
        self.put(format!("{command}\n").as_bytes(), self.host.clone())
            .await?;

        // The command is named and the output counted, never written
        // down. A `show running-config` is the most sensitive thing on a
        // switch and this file is made to be sent to somebody.
        let started = std::time::Instant::now();
        let result = self.read_raw_until_prompt(Some(command)).await;
        match &result {
            Ok(Reading { raw, .. }) => crate::say!(
                crate::debuglog::Area::Ssh,
                "{}: ran `{command}` in {}ms, {} bytes, {} lines{}",
                self.host,
                started.elapsed().as_millis(),
                raw.len(),
                raw.lines().count(),
                // Said outright rather than left to be read off the
                // byte count, which is how the whole Aruba diagnosis had to be
                // done. The device's own message is not quoted.
                if crate::cli::command_was_rejected(&extract_output(
                    &crate::cli::readable(raw),
                    command
                ))
                .is_some()
                {
                    " — the device rejected it"
                } else {
                    ""
                },
            ),
            Err(e) => crate::say!(
                crate::debuglog::Area::Ssh,
                "{}: `{command}` failed after {}ms — {e}",
                self.host,
                started.elapsed().as_millis(),
            ),
        }
        let Reading {
            raw,
            prompt,
            closed,
        } = result?;
        // A session the device ended part-way through its answer has not
        // answered. What arrived is kept to be looked at, and is never
        // handed back as the answer: a configuration cut short and filed
        // as a backup is trusted until the day it is restored.
        if closed && prompt.is_none() {
            let lines = extract_output(&crate::cli::readable(&raw), command)
                .lines()
                .count();
            crate::say!(
                crate::debuglog::Area::Ssh,
                "{}: the session closed while `{command}` was answering, {lines} lines in; not kept as its answer",
                self.host,
            );
            self.partial = raw;
            return Err(SshError::ClosedMidCommand {
                host: self.host.clone(),
                command: command.to_string(),
                lines,
            });
        }
        if prompt.is_some() {
            self.last_prompt = prompt;
        }
        // As text, before anything reads it. A device that paints its
        // screen wraps the echo in cursor moves, and an echo that cannot be
        // found is an echo that is never removed.
        let output = extract_output(&crate::cli::readable(&raw), command);
        if let Some(capture) = &self.options.support_capture {
            // The log names the file the reply went to — the file,
            // never the reply.
            if let Some(file) = capture.record(&self.host, command, &output) {
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{}: `{command}` kept as replies/{file}",
                    self.host
                );
            }
        }
        Ok(output)
    }

    /// The prompt the device drew last.
    pub fn stands_at(&self) -> &str {
        &self.last_prompt.as_ref().unwrap_or(&self.prompt).text
    }

    /// [`Device::run`] with a time limit of its own for this one command, in
    /// place of the session's.
    pub async fn run_within(&mut self, command: &str, limit: Duration) -> Result<String, SshError> {
        let whole = self.options.command_timeout;
        self.options.command_timeout = limit;
        let out = self.run(command).await;
        self.options.command_timeout = whole;
        out
    }

    /// Waits out the answer to a command that was given up on.
    ///
    /// The device goes on writing that answer, and then draws its prompt.
    /// A command sent meanwhile read the rest of it as its own answer: one
    /// command's output under another's name in a capture, and every
    /// answer after it one behind. So what is left of it is read first, to
    /// the session's prompt, and thrown away; if it has not ended in
    /// [`BACK_IN_STEP`] the new command is not sent, and says why.
    async fn back_in_step(&mut self, command: &str) -> Result<(), SshError> {
        if !self.out_of_step {
            return Ok(());
        }
        let whole = self.options.command_timeout;
        self.options.command_timeout = whole.min(BACK_IN_STEP);
        // Nobody is shown the rest of an answer they stopped waiting for.
        let watch = self.watch.take();
        let read = self
            .read_raw_until_prompt(Some("<the rest of an earlier answer>"))
            .await;
        self.watch = watch;
        self.options.command_timeout = whole;
        match read {
            Ok(Reading {
                prompt: Some(_), ..
            }) => {
                self.out_of_step = false;
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{}: the answer given up on has ended; in step again for `{command}`",
                    self.host
                );
                Ok(())
            }
            _ => Err(SshError::StillAnswering {
                host: self.host.clone(),
                command: command.to_string(),
            }),
        }
    }

    /// Runs one command that asks something before it finishes — `copy`
    /// asking for a file name — and answers each question named in
    /// `answers` (a phrase on the line asking, matched case-insensitively,
    /// and the reply sent). A question that is not named is never
    /// answered: the command then times out rather than agree to
    /// something nobody chose.
    pub async fn run_answering(
        &mut self,
        command: &str,
        answers: &[(&str, &[u8])],
    ) -> Result<String, SshError> {
        self.answers = answers
            .iter()
            .map(|(q, a)| (q.to_ascii_lowercase(), a.to_vec()))
            .collect();
        let out = self.run(command).await;
        self.answers.clear();
        out
    }

    /// [`Device::run_answering`] with a time limit of its own for this one
    /// command, in place of the session's.
    pub async fn run_answering_within(
        &mut self,
        command: &str,
        answers: &[(&str, &[u8])],
        limit: Duration,
    ) -> Result<String, SshError> {
        let whole = self.options.command_timeout;
        self.options.command_timeout = limit;
        let out = self.run_answering(command, answers).await;
        self.options.command_timeout = whole;
        out
    }

    /// Reads until the device draws its prompt, returning the prompt itself.
    async fn read_until_prompt(&mut self, command: Option<&str>) -> Result<Prompt, SshError> {
        let Reading { raw, prompt, .. } = self.read_raw_until_prompt(command).await?;
        // The rendered screen is what found it. The raw buffer is the fallback
        // for a channel that closed before the loop got that far.
        prompt
            .or_else(|| find_prompt(&raw))
            .ok_or_else(|| SshError::NoPrompt {
                host: self.host.clone(),
            })
    }

    /// The read loop. Renders what the device draws, and stops when it has
    /// drawn a prompt.
    ///
    /// **It keeps two views of the same bytes, and they answer different
    /// questions**. The raw buffer is *what the device said*, and it
    /// is what a capture is extracted from — a 200-row screen would scroll the
    /// top off a long `show run`. The [`Screen`] is *has the device finished
    /// talking*, and it is the only one of the two that can answer, because a
    /// device paints: it clears, positions the cursor, overwrites, repaints.
    /// Read as a stream, a prompt followed by an erase sequence ends in the
    /// `K` of the erase, and for four rounds on one Aruba that meant a prompt
    /// arrived every time and was recognised none of them.
    ///
    /// Paging is answered rather than treated as the end of output: on a
    /// device where `terminal length 0` was refused, stopping at the first
    /// `--More--` would truncate every long capture.
    ///
    /// **A prompt is recognised by its shape, and output can have the
    /// shape.** While a command is answering, a prompt is believed at once
    /// only where it is plainly the session's own ([`crate::cli::prompt_is_own`]);
    /// any other line that reads like one is believed after the device has
    /// said nothing for [`PROMPT_QUIET`], and forgotten if more arrives. The
    /// login is read as it always was: there is no prompt yet to compare
    /// with.
    async fn read_raw_until_prompt(&mut self, command: Option<&str>) -> Result<Reading, SshError> {
        let mut buffer = String::new();
        // A line that reads like a prompt and is not plainly this
        // session's: the end of the answer if nothing follows it.
        let mut doubted: Option<Prompt> = None;
        let mut screen = Screen::new(PTY_ROWS, PTY_COLS);
        let whole = match (command, self.options.prompt_wait) {
            (None, Some(login)) => login.max(self.options.command_timeout),
            _ => self.options.command_timeout,
        };
        let deadline = tokio::time::Instant::now() + whole;
        // Which line a continuation was last answered for. The buffer
        // only grows, so without this a banner that stays the last line is
        // answered again on every chunk — keystrokes nobody asked for, sent to
        // somebody's production switch. A genuine second page starts a new
        // line and so is still answered.
        let mut answered_line: Option<usize> = None;
        // Where the notice to accept that has been accepted stands.
        let mut accepted_notice: Option<usize> = None;
        // The same, for a question `run_answering` was told to answer.
        let mut answered_question: Option<usize> = None;
        // The login only. See `SshOptions::login_transcript`.
        let recording = command.is_none();
        // A character whose bytes fall across two packets is read whole.
        let mut chars = crate::cli::WholeChars::default();

        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                self.partial = buffer.clone();
                self.out_of_step = command.is_some();
                return Err(self.timed_out(command, &buffer));
            }

            let wait = if doubted.is_some() {
                remaining.min(PROMPT_QUIET)
            } else {
                remaining
            };
            let data = match timeout(wait, self.channel.wait()).await {
                Err(_) => {
                    // Quiet since a line that read like a prompt: it was one.
                    if let Some(prompt) = doubted.take() {
                        return Ok(Reading {
                            raw: buffer,
                            prompt: Some(prompt),
                            closed: false,
                        });
                    }
                    self.partial = buffer.clone();
                    self.out_of_step = command.is_some();
                    return Err(self.timed_out(command, &buffer));
                }
                // The channel closed. Whatever arrived is all there is.
                Ok(None) => {
                    let prompt = self.prompt_at_close(command, &screen, &buffer);
                    return Ok(Reading {
                        raw: buffer,
                        prompt,
                        closed: true,
                    });
                }
                Ok(Some(msg)) => match msg {
                    // Stderr is the same screen to a terminal, was
                    // that it used to be appended and then never checked for a
                    // prompt — so a device that drew one there waited for the
                    // timeout.
                    ChannelMsg::Data { ref data } | ChannelMsg::ExtendedData { ref data, .. } => {
                        data.to_vec()
                    }
                    ChannelMsg::Eof | ChannelMsg::Close => {
                        let prompt = self.prompt_at_close(command, &screen, &buffer);
                        return Ok(Reading {
                            raw: buffer,
                            prompt,
                            closed: true,
                        });
                    }
                    _ => continue,
                },
            };
            if doubted.take().is_some() {
                // Named, never quoted: the line is the device's output.
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{}: a line of `{}` read like a prompt and more followed it; still reading",
                    self.host,
                    command.unwrap_or("<login>"),
                );
            }

            if recording {
                record_login(&self.options.login_transcript, &data);
            }
            let text = chars.text(&data);
            if let (Some(w), false) = (&self.watch, recording) {
                let _ = w.send(text.to_string());
            }
            buffer.push_str(&text);
            // Bounded in bytes as well as in seconds.
            if buffer.len() > self.options.max_output_bytes {
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{}: `{}` passed {} bytes without a prompt; abandoned",
                    self.host,
                    command.unwrap_or("<login>"),
                    self.options.max_output_bytes,
                );
                self.out_of_step = command.is_some();
                return Err(SshError::OutputTooLarge {
                    host: self.host.clone(),
                    command: command.unwrap_or(LOGIN_READ).to_string(),
                    limit: self.options.max_output_bytes,
                });
            }

            // The device measuring the terminal. It will not
            // draw a prompt until it is told where the cursor is, which is the
            // whole reason PuTTY could log into an Aruba that this client
            // could not. The screen answers from where the cursor actually is,
            // having tracked every move, wrap and scroll that put it there.
            let replies = screen.feed(&data);
            if !replies.is_empty() {
                let (row, col) = screen.cursor();
                crate::say!(
                    crate::debuglog::Area::Ssh,
                    "{}: it asked where the cursor was; answered row {row}, column {col}",
                    self.host,
                );
                let _ = self.put(replies.as_slice(), self.host.clone()).await;
            }

            // One table for everything a device holds the
            // session open with — a pager, a banner waiting on a keypress, a
            // FIPS box waiting for `a`. Only continuations are answered; a
            // prompt that decides something never is.
            let line_start = buffer.rfind('\n').map_or(0, |i| i + 1);
            // A notice to accept is found anywhere in what has arrived, and
            // is still there when the prompt is drawn on the line after it:
            // once it has been answered, only something written after it
            // is looked at.
            let notice = crate::cli::accept_notice_at(&buffer);
            let from = match (notice, accepted_notice) {
                (Some(at), Some(done)) if at == done => {
                    buffer[at..].find('\n').map_or(buffer.len(), |i| at + i + 1)
                }
                _ => 0,
            };
            if answered_line != Some(line_start) {
                if let Some(reply) = crate::cli::continuation_reply(&buffer[from..]) {
                    if from == 0 {
                        accepted_notice = notice;
                    }
                    crate::say!(
                        crate::debuglog::Area::Ssh,
                        "{}: holding on {:?}; answered {}",
                        self.host,
                        crate::cli::visible_text(buffer.lines().last().unwrap_or("")),
                        keys_in_words(reply),
                    );
                    let _ = self.put(reply, self.host.clone()).await;
                    answered_line = Some(line_start);
                }
            }

            if command.is_none() {
                self.answer_shell_login(&buffer).await?;
            }

            if !self.answers.is_empty() {
                // The question's own line, found in the buffer without the
                // newline the device echoes back once it is answered — so
                // the echo is not taken for the question asked again.
                let tail = buffer.trim_end();
                let question_start = tail.rfind('\n').map_or(0, |i| i + 1);
                if answered_question != Some(question_start) {
                    let last =
                        crate::cli::visible_text(&tail[question_start..]).to_ascii_lowercase();
                    if let Some((_, reply)) =
                        self.answers.iter().find(|(q, _)| last.contains(q.as_str()))
                    {
                        let reply = reply.clone();
                        let _ = self.put(reply.as_slice(), self.host.clone()).await;
                        answered_question = Some(question_start);
                        continue;
                    }
                }
            }

            // The screen first, because it is the one that can read a painted
            // prompt. The raw buffer stays as a fallback so that no device
            // which already worked can stop working.
            if let Some(prompt) = prompt_drawn(&screen, &buffer).or_else(|| find_prompt(&buffer)) {
                if command.is_none() || self.is_own(&prompt, &buffer) {
                    return Ok(Reading {
                        raw: buffer,
                        prompt: Some(prompt),
                        closed: false,
                    });
                }
                doubted = Some(prompt);
            }
        }
    }

    /// Answers a login the device asks for in its shell while its login
    /// is read, as a Cisco AireOS wireless controller does once it has
    /// taken any SSH login (`User:`, then `Password:`). The user name is
    /// typed only where that question is all there is on the line the
    /// device waits on, and once; the password only after it, where the
    /// device then asks for one. A notice that names a user is typed
    /// nothing. The user name asked for again is a refused login
    /// ([`SshError::AuthFailed`]), and nothing more is typed. Each line is
    /// ended as a command's is.
    ///
    /// Without it a crawl sat at `User:` until the login timed out, and
    /// the controller was reported as a device that stopped responding.
    async fn answer_shell_login(&mut self, buffer: &str) -> Result<(), SshError> {
        let Some(login) = self.shell_login.as_mut() else {
            return Ok(());
        };
        let line_start = buffer.rfind('\n').map_or(0, |i| i + 1);
        let open = crate::cli::visible_text(&buffer[line_start..]);
        let open = open.trim();
        let typed = if open.eq_ignore_ascii_case(SHELL_LOGIN_USER) {
            match login.user_at {
                // This very line, drawn in more than one piece.
                Some(at) if at == line_start => return Ok(()),
                Some(_) => None,
                None if login.username.is_empty()
                    || login.username.chars().any(char::is_control) =>
                {
                    None
                }
                None => {
                    login.user_at = Some(line_start);
                    Some(format!("{}\n", login.username))
                }
            }
        } else if login.user_at.is_some() && !login.password_sent && waits_for_password(open) {
            login.password_sent = true;
            Some(format!("{}\n", login.password.expose()))
        } else {
            return Ok(());
        };
        let Some(typed) = typed else {
            crate::say!(
                crate::debuglog::Area::Ssh,
                "{}: its shell asked for the user name again; the login was refused",
                self.host,
            );
            return Err(SshError::AuthFailed {
                host: self.host.clone(),
            });
        };
        // Which of the two was typed is said; neither is written down.
        crate::say!(
            crate::debuglog::Area::Ssh,
            "{}: its shell asked for the login again; answered {}",
            self.host,
            if self.shell_login.as_ref().is_some_and(|l| l.password_sent) {
                "the password"
            } else {
                "the user name"
            },
        );
        self.put(typed.as_bytes(), self.host.clone()).await
    }

    /// Whether a prompt found while a command answers is plainly this
    /// session's own, drawn and left.
    fn is_own(&self, found: &Prompt, raw: &str) -> bool {
        let known: Vec<&Prompt> = std::iter::once(&self.prompt)
            .chain(self.last_prompt.as_ref())
            .collect();
        crate::cli::prompt_is_own(found, &known, raw)
    }

    /// The prompt a closed channel ended at. For a command, only the
    /// session's own counts: a line of output that reads like a prompt,
    /// with the device gone, is where the answer was cut.
    fn prompt_at_close(&self, command: Option<&str>, screen: &Screen, raw: &str) -> Option<Prompt> {
        let found = prompt_drawn(screen, raw);
        match command {
            Some(_) => found.filter(|p| self.is_own(p, raw)),
            None => found,
        }
    }

    /// Send each chunk of every later command's output to `tx` as it
    /// arrives; `None` stops it.
    pub fn watch(&mut self, tx: Option<mpsc::UnboundedSender<String>>) {
        self.watch = tx;
    }

    /// What `command` had printed when it last timed out, as text,
    /// its echo removed — and forgotten once taken.
    pub fn take_partial(&mut self, command: &str) -> String {
        let raw = std::mem::take(&mut self.partial);
        extract_output(&crate::cli::readable(&raw), command)
    }

    fn timed_out(&self, command: Option<&str>, buffer: &str) -> SshError {
        SshError::CommandTimeout {
            host: self.host.clone(),
            command: command.unwrap_or(LOGIN_READ).to_string(),
            last_seen: last_seen_for(command, buffer),
        }
    }

    /// Escalates to enable mode, if the device left us in user mode.
    ///
    /// Worth doing before a configuration capture rather than after: from user
    /// mode `show running-config` returns an error, and an error saved as a
    /// backup is worse than a backup that failed.
    pub async fn enable(&mut self, password: Option<&Secret>) -> Result<bool, SshError> {
        Ok(self.escalate(password).await? == Escalated::Privileged)
    }

    /// [`Device::enable`], telling a password that was refused from a device
    /// that was simply left in user mode.
    pub async fn escalate(&mut self, password: Option<&Secret>) -> Result<Escalated, SshError> {
        if self.prompt.enabled {
            return Ok(Escalated::Privileged);
        }
        self.back_in_step("enable").await?;
        self.put(&b"enable\n"[..], self.host.clone()).await?;

        // The device answers with a password prompt, which is not a CLI prompt,
        // so the ordinary read loop would wait for one that never comes.
        let mut buffer = String::new();
        // The secret is given once, and only to a line that asks for it.
        let mut given = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Ok(Escalated::UserMode);
            }
            match timeout(remaining, self.channel.wait()).await {
                Ok(Some(ChannelMsg::Data { ref data })) => {
                    buffer.push_str(&String::from_utf8_lossy(data));
                    // Back at a prompt: that is the answer, whatever was
                    // said on the way. A refusal that names a password
                    // (`% No password set`, `Invalid password`) used to be
                    // taken for the question, and the secret was typed at
                    // the prompt that followed it, as a command.
                    if let Some(p) = find_prompt(&buffer) {
                        self.prompt = p;
                        return Ok(Escalated::at(self.prompt.enabled, given, password));
                    }
                    if waits_for_password(&buffer) {
                        // Asked a second time, the secret was refused: an
                        // empty line until the device gives up, never the
                        // secret again.
                        let secret = if given {
                            ""
                        } else {
                            password.map(|p| p.expose()).unwrap_or("")
                        };
                        given = true;
                        let _ = self
                            .put(format!("{secret}\n").as_bytes(), self.host.clone())
                            .await;
                        buffer.clear();
                    }
                }
                Ok(Some(_)) => {}
                _ => return Ok(Escalated::UserMode),
            }
        }
    }

    pub fn hostname(&self) -> &str {
        &self.prompt.hostname
    }

    /// From this device's own prompt, open an SSH session to
    /// `address` and land at its prompt — a jump. The command is spelled the
    /// way this device spells it (`dialect`), the fingerprint question is
    /// answered and the password typed by [`crate::hop`]'s state machine,
    /// and on success this `Device` is now driving the device at `address`
    /// over the same channel. Paging is turned off there, as `connect` does.
    ///
    /// The password is never logged and never sent before the far device's
    /// own prompt asks for it; the intermediate keeps no record of the hop.
    pub async fn hop_to(
        &mut self,
        dialect: crate::hop::HopDialect,
        user: &str,
        address: &str,
        password: &Secret,
        progress: Option<&mpsc::Sender<SshProgress>>,
    ) -> Result<(), SshError> {
        self.hop_typing(
            dialect.ssh_command(user, address),
            22,
            user,
            address,
            password,
            progress,
        )
        .await
        .map(|_| ())
    }

    /// [`Self::hop_to`] with the command already spelled for this device,
    /// which may name the port to reach `address` on
    /// ([`crate::hop::HopDialect::ssh_command_in_run`]). Where it names
    /// `port` and nothing answers there, it is typed once more without it:
    /// the answer says which of the two landed.
    pub async fn hop_typing(
        &mut self,
        command: String,
        port: u16,
        user: &str,
        address: &str,
        password: &Secret,
        progress: Option<&mpsc::Sender<SshProgress>>,
    ) -> Result<crate::hop::HopPort, SshError> {
        let on = self
            .hop_into(command, port, user, address, password, progress)
            .await?;
        // Paging off on the device we landed on, as a login does it.
        self.turn_paging_off().await;
        Ok(on)
    }

    /// [`Self::hop_typing`] for a session engine that reads the prompts itself
    /// (a session opened with [`Device::open_for_engine`]): `from_prompt` is
    /// the prompt line the device the hop starts from drew last, `command`
    /// the `ssh` spelled for it. The same answers and the same landing;
    /// nothing is sent once landed, so paging and the rest stay the
    /// engine's.
    pub async fn hop_from(
        &mut self,
        from_prompt: &str,
        command: String,
        port: u16,
        user: &str,
        address: &str,
        password: &Secret,
    ) -> Result<crate::hop::HopPort, SshError> {
        self.prompt = find_prompt(from_prompt).unwrap_or_else(|| Prompt {
            text: from_prompt.trim().to_string(),
            ..Prompt::default()
        });
        self.hop_into(command, port, user, address, password, None)
            .await
    }

    /// The hop itself, and nothing after it: this `Device` ends at the far
    /// device's prompt with that device exactly as it was found. What a
    /// capture wants next — paging off — is [`Self::hop_to`]'s to add; a
    /// person's session leaves the far device's settings alone.
    ///
    /// `command` is the `ssh` that opens it, spelled for this device; where
    /// it names `port` and nothing answers there, it is typed once more
    /// without it. No password has been typed by then.
    async fn hop_into(
        &mut self,
        command: String,
        port: u16,
        user: &str,
        address: &str,
        password: &Secret,
        progress: Option<&mpsc::Sender<SshProgress>>,
    ) -> Result<crate::hop::HopPort, SshError> {
        use crate::hop::{Hop, HopAction, HopError, HopPort};
        let via = self.host.clone();
        let say = |p: SshProgress| {
            if let Some(tx) = progress {
                let _ = tx.try_send(p);
            }
        };
        // Nothing but a name and an address is typed on the device passed
        // through: whatever else `address` held ran there as a command.
        crate::hop::check_words(user, address).map_err(|reason| SshError::Hop {
            host: address.to_string(),
            via: via.clone(),
            reason: reason.to_string(),
        })?;
        say(SshProgress::Connecting {
            host: address.to_string(),
        });
        self.back_in_step(&command).await?;
        self.put(format!("{command}\n").as_bytes(), via.clone())
            .await?;

        let mut state = Hop::new(&self.prompt.text);
        // What came back since the last thing sent, and no more of it than
        // a login takes.
        let mut buffer = String::new();
        let patience = self.options.auth_timeout + self.options.command_timeout;
        let mut deadline = tokio::time::Instant::now() + patience;
        let to_err = |e: HopError| SshError::Hop {
            host: address.to_string(),
            via: via.clone(),
            reason: e.describe().to_string(),
        };
        let mut without_port = crate::hop::without_the_port(&command, port);
        let mut on = HopPort::AsTyped;
        let no_prompt = || SshError::Hop {
            host: address.to_string(),
            via: via.clone(),
            reason: "no prompt came back through the device before it".into(),
        };
        // The failure the output names so far, while no prompt has said
        // whether it is one: what the hop fails as if nothing follows.
        let mut named: Option<HopError> = None;
        let landed_prompt = loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(named.map_or_else(no_prompt, to_err));
            }
            let wait = match named {
                Some(_) => remaining.min(crate::hop::SETTLE),
                None => remaining,
            };
            let msg = match timeout(wait, self.channel.wait()).await {
                Err(_) => return Err(named.map_or_else(no_prompt, to_err)),
                Ok(None) => return Err(to_err(named.unwrap_or(HopError::Unreachable))),
                Ok(Some(m)) => m,
            };
            match msg {
                ChannelMsg::Data { ref data } | ChannelMsg::ExtendedData { ref data, .. } => {
                    buffer.push_str(&String::from_utf8_lossy(data));
                    crate::hop::keep_tail(&mut buffer);
                }
                ChannelMsg::Eof | ChannelMsg::Close => {
                    return Err(to_err(named.unwrap_or(HopError::Unreachable)))
                }
                _ => continue,
            }
            // Judge on the rendered text, the same as the ordinary read loop.
            let rendered = crate::cli::readable(&buffer);
            match state.advance(&rendered) {
                HopAction::Wait => {
                    named = crate::hop::failure_when_nothing_follows(&rendered);
                }
                HopAction::Send(line) => {
                    // The client's question about the next device's key. One
                    // that is not the key remembered for it from here is
                    // refused before the password, as on a connection of
                    // Corelens's own.
                    if let Some(shown) = state.shown_key() {
                        let on = if on == HopPort::AsTyped { port } else { 22 };
                        if let Err(why) = self.hop_key(address, &via, on, shown) {
                            let _ = self.put(b"no\n", via.clone()).await;
                            return Err(SshError::Hop {
                                host: address.to_string(),
                                via: via.clone(),
                                reason: why,
                            });
                        }
                    }
                    self.put(format!("{line}\n").as_bytes(), via.clone())
                        .await?;
                    buffer.clear();
                    named = None;
                }
                HopAction::SendPassword => {
                    say(SshProgress::Authenticating {
                        host: address.to_string(),
                    });
                    self.put(format!("{}\n", password.expose()).as_bytes(), via.clone())
                        .await?;
                    buffer.clear();
                    named = None;
                }
                // The prompt is back, so the command can be typed again.
                HopAction::Failed(e) if e.goes_again_without_a_port() => {
                    let Some(plain) = without_port.take().filter(|_| !state.heard_from_the_next())
                    else {
                        return Err(to_err(e));
                    };
                    crate::say!(
                        crate::debuglog::Area::Ssh,
                        "{via}: nothing answered on {address} port {port} ({}); the hop is typed once more without the port, so to 22",
                        e.describe()
                    );
                    self.put(format!("{plain}\n").as_bytes(), via.clone())
                        .await?;
                    state = Hop::new(&self.prompt.text);
                    buffer.clear();
                    named = None;
                    deadline = tokio::time::Instant::now() + patience;
                    on = HopPort::Usual;
                }
                HopAction::Failed(e) => return Err(to_err(e)),
                HopAction::Landed => break find_prompt(&rendered),
            }
        };

        // We are at the new device now. Take the prompt we landed on, and
        // move the host this Device reports to the address it reached, so
        // errors and the debug log name the right one.
        // Never without its prompt: with none read, the session kept the
        // prompt of the device it came from, and its name and privilege.
        let Some(landed) = landed_prompt else {
            return Err(SshError::Hop {
                host: address.to_string(),
                via: via.clone(),
                reason: "no prompt came back through the device before it".into(),
            });
        };
        self.host = address.to_string();
        self.prompt = landed;
        self.landed_on = buffer;
        say(SshProgress::Ready {
            host: address.to_string(),
            hostname: self.prompt.hostname.clone(),
        });
        Ok(on)
    }

    /// Whether `shown`, the key of `address` as the client of `via` showed
    /// it, may be accepted: the key remembered for the device itself or for
    /// it as reached from there, or one met for the first time, which is
    /// remembered. Kept under a name of its own, since another client may
    /// be given another of the device's keys.
    fn hop_key(&self, address: &str, via: &str, port: u16, shown: &str) -> Result<(), String> {
        let mut store = self
            .host_keys
            .lock()
            .map_err(|_| "the remembered host keys could not be read".to_string())?;
        if store.known(address, port).as_deref() == Some(shown) {
            return Ok(());
        }
        let from = format!("{address} via {via}");
        match store.check(&from, port, shown) {
            HostKeyVerdict::Known => Ok(()),
            HostKeyVerdict::New => store.meet(&from, port, shown),
            HostKeyVerdict::Changed { remembered } => {
                Err(changed_key_message(&from, port, &remembered, shown))
            }
        }
    }

    /// What the device says it is: the first answer to one of the version
    /// commands that identifies a platform, or nothing when none does.
    ///
    /// The spellings are asked as [`crate::dialect::VersionProbe`] orders
    /// them, so a Unix shell that has said it has no such program is asked
    /// only the ones a shell runs.
    pub async fn banner(&mut self) -> Option<String> {
        let mut probe = crate::dialect::VersionProbe::new();
        while let Some(command) = probe.next_command() {
            probe.answered(self.run(command).await.unwrap_or_default());
        }
        Some(probe.into_banner()).filter(|banner| !banner.is_empty())
    }

    /// This session, handed over as it stands to somebody at a keyboard:
    /// the same connection and the same channel, with nothing reading it
    /// for prompts any more. What a hop landed on is the first thing it
    /// reads: the device drew its prompt to whoever logged in, and a person
    /// given the session without it saw an empty screen until a key was
    /// pressed.
    pub fn into_shell(self) -> Shell {
        let mut shell = Shell::over(self.host, self.handle, self.channel, self.jump);
        shell.arrived = self.landed_on.trim_start().as_bytes().to_vec();
        shell
    }

    pub async fn close(self) {
        close_session(self.channel, self.handle, self.jump).await;
    }
}

/// An interactive shell on a device: bytes in, bytes out, nothing interpreted.
///
/// `Device` is the other way to use the same connection — it drives the CLI,
/// reads until it recognises a prompt, strips echo and answers `--More--`.
/// That is exactly wrong for a person at a keyboard: they want the device's
/// own screen, escape sequences and all, and a terminal emulator on the other
/// end to draw it. So this shares the handshake and then stays out of the way.
///
/// It reads and writes raw bytes and knows nothing about prompts, paging or
/// enable. The PTY is sized by the terminal that will draw it, and resized
/// when that terminal is.
pub struct Shell {
    host: String,
    handle: client::Handle<Verifier>,
    channel: russh::Channel<client::Msg>,
    /// The jump server's connection, when the session runs through one.
    jump: Option<client::Handle<Verifier>>,
    /// What was typed and the device has not taken yet.
    typed: Outbox,
    /// Writes `typed` as the device's window allows. Kept, not made anew
    /// for each write: one that is dropped part-way still holds what it
    /// took, and hands it over when it is asked again.
    writer: std::pin::Pin<Box<dyn tokio::io::AsyncWrite + Send + Sync>>,
    /// What the device sent before this was a person's session, for the
    /// first [`Shell::read`].
    arrived: Vec<u8>,
}

impl Shell {
    /// A session over a channel whose shell is open.
    fn over(
        host: String,
        handle: client::Handle<Verifier>,
        channel: russh::Channel<client::Msg>,
        jump: Option<client::Handle<Verifier>>,
    ) -> Self {
        Shell {
            writer: Box::pin(channel.make_writer()),
            typed: Outbox::default(),
            arrived: Vec::new(),
            host,
            handle,
            channel,
            jump,
        }
    }

    /// Connects, authenticates and asks for a shell on a PTY of this size.
    ///
    /// The terminal type is `xterm-256color` rather than the `vt100` a capture
    /// asks for: a capture wants the plainest output a device will give, and a
    /// person wants the device to use the colour and the line editing it has.
    pub async fn open(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
        cols: u32,
        rows: u32,
        progress: Option<mpsc::Sender<SshProgress>>,
    ) -> Result<Self, SshError> {
        let say = |p: SshProgress| {
            if let Some(tx) = &progress {
                let _ = tx.try_send(p);
            }
        };

        say(SshProgress::Connecting {
            host: host.to_string(),
        });

        let rejection = Arc::new(std::sync::Mutex::new(None));
        let verifier = Verifier {
            host: host.to_string(),
            port: options.port,
            store,
            rejection: Arc::clone(&rejection),
            negotiated: Default::default(),
            windows: None,
        };

        // A person leaves a session open while they think. Five minutes of
        // silence is not a dead connection, so this one keeps going where
        // a crawl's does not.
        //
        // The keepalive is *not* set here, and that is the point:
        // russh would send it from inside its own loop, where nothing can
        // see it happen. `keepalive()` below is driven by the session task
        // instead, on an interval the operator sets, so the window can say
        // when the device was last spoken to. With none set, russh is left
        // out of deciding a session is dead.
        let config = Arc::new(session_config(network_device_algorithms(), None, None));

        say(SshProgress::CheckingHostKey {
            host: host.to_string(),
        });

        let connect = handshaken(
            host,
            options.port,
            (options.connect_timeout, options.silent_wait),
            config,
            verifier,
        );
        let mut handle = match connect.await? {
            Err(e) => {
                if let Some(why) = rejection.lock().unwrap().take() {
                    return Err(SshError::HostKeyChanged(why));
                }
                return Err(not_connected(host, options.port, e));
            }
            Ok(h) => h,
        };

        say(SshProgress::Authenticating {
            host: host.to_string(),
        });
        let auth = authenticate(&mut handle, host, credentials, &say);
        match timeout(options.auth_timeout, auth).await {
            Err(_) => {
                return Err(SshError::AuthTimeout {
                    host: host.to_string(),
                    timeout: options.auth_timeout,
                })
            }
            Ok(result) => result?,
        }

        let channel = handle
            .channel_open_session()
            .await
            .map_err(|e| SshError::Protocol {
                host: host.to_string(),
                source: e,
            })?;
        let (cols, rows) = sane_size(cols, rows);
        channel
            .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
            .await
            .map_err(|e| SshError::Protocol {
                host: host.to_string(),
                source: e,
            })?;
        channel
            .request_shell(true)
            .await
            .map_err(|e| SshError::Protocol {
                host: host.to_string(),
                source: e,
            })?;

        say(SshProgress::Ready {
            host: host.to_string(),
            hostname: String::new(),
        });

        Ok(Shell::over(host.to_string(), handle, channel, None))
    }

    /// Keystrokes, as typed. Nothing is added — not even a newline. They
    /// go at once where the device takes them; what it does not take yet
    /// waits, in order, and goes while the session is read, so a device
    /// that stops taking input is still read and can still be left.
    pub async fn send(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        self.typed.push(bytes);
        while !self.typed.is_empty() {
            tokio::select! {
                biased;
                wrote = self.writer.write(self.typed.rest()) => match wrote {
                    Ok(n) => self.typed.wrote(n),
                    Err(source) => {
                        return Err(SshError::Protocol {
                            host: self.host.clone(),
                            source: russh::Error::IO(source),
                        })
                    }
                },
                _ = std::future::ready(()) => break,
            }
        }
        Ok(())
    }

    /// How much of what was typed the device has not taken yet.
    pub fn waiting(&self) -> crate::outbox::Waiting {
        self.typed.waiting()
    }

    /// Tells the device we are still here, without typing anything into the
    /// session.
    ///
    /// This is an SSH-level global request, and writes nothing to the shell:
    /// a newline sent into somebody's half-typed command line is how a
    /// keepalive turns into a configuration change. What it stops is the NAT
    /// or firewall in between quietly dropping a connection nobody is using.
    /// A device's own CLI idle timer counts only what arrives in the session,
    /// which is what [`Shell::stay_awake`] adds, carefully.
    ///
    /// It cannot promise the device answered: SSH keepalives are fire and
    /// forget unless the peer chooses to reply. What it does prove is that
    /// this end is still connected, which is what fails first when a session
    /// has gone away underneath.
    pub async fn keepalive(&self) -> Result<(), SshError> {
        self.handle
            .send_keepalive(true)
            .await
            .map_err(|e| SshError::Protocol {
                host: self.host.clone(),
                source: e,
            })
    }

    /// A keepalive tick: the SSH keepalive, and, when `awake` says the line
    /// is a bare prompt nobody is typing at, a space and a backspace so the
    /// device's own idle timer is reset too (see [`crate::awake`]). Returns
    /// whether the command line was nudged.
    pub async fn stay_awake(
        &mut self,
        awake: &mut crate::awake::KeepAwake,
    ) -> Result<bool, SshError> {
        self.keepalive().await?;
        match awake.nudge() {
            Some(bytes) => {
                self.send(bytes).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// The window changed size, so the device should rewrap.
    pub async fn resize(&mut self, cols: u32, rows: u32) -> Result<(), SshError> {
        let (cols, rows) = sane_size(cols, rows);
        self.channel
            .window_change(cols, rows, 0, 0)
            .await
            .map_err(|e| SshError::Protocol {
                host: self.host.clone(),
                source: e,
            })
    }

    /// The next bytes the device sent, or `None` when the session has ended.
    ///
    /// Standard error is returned alongside standard output, because a
    /// terminal has one screen and that is where a device's warnings belong.
    pub async fn read(&mut self) -> Option<Vec<u8>> {
        if !self.arrived.is_empty() {
            return Some(std::mem::take(&mut self.arrived));
        }
        loop {
            let message = tokio::select! {
                message = self.channel.wait() => message,
                wrote = self.writer.write(self.typed.rest()), if !self.typed.is_empty() => {
                    match wrote {
                        Ok(n) => {
                            self.typed.wrote(n);
                            continue;
                        }
                        Err(_) => return None,
                    }
                }
            };
            match message {
                None => return None,
                Some(ChannelMsg::Data { data }) => return Some(data.to_vec()),
                Some(ChannelMsg::ExtendedData { data, .. }) => return Some(data.to_vec()),
                Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) => return None,
                Some(_) => continue,
            }
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub async fn close(self) {
        close_session(self.channel, self.handle, self.jump).await;
    }
}

/// A connection to a server that takes no terminal and no shell: each
/// command is run on a channel of its own ([`Remote::start`]), its input
/// written to it and what it writes read as two streams.
///
/// For a server whose commands are whole programs with their own input,
/// where a terminal would only add its echo and its line editing. The
/// host key is checked against the store before any credential is sent,
/// as for every other session here.
pub struct Remote {
    host: String,
    handle: client::Handle<Verifier>,
}

/// What a command on a [`Remote`] did next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrote {
    /// On its standard output.
    Out(Vec<u8>),
    /// On its standard error.
    Err(Vec<u8>),
    /// It ended, with this exit status.
    Exit(u32),
    /// The server closed the channel: nothing more comes.
    Closed,
    /// Nothing within the wait.
    Quiet,
}

/// One command running on a [`Remote`].
pub struct Running {
    host: String,
    channel: russh::Channel<client::Msg>,
}

impl Remote {
    /// Connects and authenticates, and opens nothing.
    pub async fn connect(
        host: &str,
        credentials: &Credentials,
        options: SshOptions,
        store: Arc<std::sync::Mutex<HostKeyStore>>,
    ) -> Result<Self, SshError> {
        let (handle, _, _) = Device::authenticated(
            host,
            credentials,
            &options,
            store,
            &None,
            false,
            None,
            None,
            None,
        )
        .await?;
        Ok(Remote {
            host: host.to_string(),
            handle,
        })
    }

    /// Starts `command` on a channel of its own, with no terminal. The
    /// server hands the line to the account's shell; nothing of it is
    /// quoted or changed here.
    pub async fn start(&self, command: &str) -> Result<Running, SshError> {
        let protocol = |e: russh::Error| SshError::Protocol {
            host: self.host.clone(),
            source: e,
        };
        let unanswered = |what: &'static str| SshError::Unanswered {
            host: self.host.clone(),
            what,
            wait: WRITE_WAIT,
        };
        let channel = timeout(WRITE_WAIT, self.handle.channel_open_session())
            .await
            .map_err(|_| unanswered("the request for a session channel"))?
            .map_err(protocol)?;
        timeout(WRITE_WAIT, channel.exec(false, command))
            .await
            .map_err(|_| unanswered("the request to run a command"))?
            .map_err(protocol)?;
        Ok(Running {
            host: self.host.clone(),
            channel,
        })
    }

    /// Whether the connection is still there.
    pub fn is_open(&self) -> bool {
        !self.handle.is_closed()
    }

    pub async fn close(self) {
        let _ = timeout(
            CLOSE_WAIT,
            self.handle
                .disconnect(Disconnect::ByApplication, "", "English"),
        )
        .await;
    }
}

impl Running {
    /// Writes to the command's standard input.
    pub async fn write(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        match timeout(WRITE_WAIT, self.channel.data(bytes)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(SshError::Protocol {
                host: self.host.clone(),
                source: e,
            }),
            Err(_) => Err(SshError::Unanswered {
                host: self.host.clone(),
                what: "what was written to the command",
                wait: WRITE_WAIT,
            }),
        }
    }

    /// Ends the command's standard input.
    pub async fn end_input(&mut self) -> Result<(), SshError> {
        self.channel.eof().await.map_err(|e| SshError::Protocol {
            host: self.host.clone(),
            source: e,
        })
    }

    /// What the command does next, waiting no longer than `wait`.
    pub async fn next(&mut self, wait: Duration) -> Wrote {
        loop {
            match timeout(wait, self.channel.wait()).await {
                Err(_) => return Wrote::Quiet,
                Ok(None) | Ok(Some(ChannelMsg::Close)) => return Wrote::Closed,
                Ok(Some(ChannelMsg::Data { data })) => return Wrote::Out(data.to_vec()),
                Ok(Some(ChannelMsg::ExtendedData { data, ext: 1 })) => {
                    return Wrote::Err(data.to_vec())
                }
                Ok(Some(ChannelMsg::ExitStatus { exit_status })) => {
                    return Wrote::Exit(exit_status)
                }
                // End of its output, a window change, an answer to a
                // request: the close that follows is what ends the read.
                Ok(Some(_)) => {}
            }
        }
    }

    /// Closes the channel. A server may leave the program running: what
    /// has to end is ended by the caller before this.
    pub async fn close(self) {
        let _ = timeout(CLOSE_WAIT, self.channel.close()).await;
    }
}

/// Ends a session: end of input on its channel, the connection closed, and
/// the jump server's connection after it when the session ran through one.
/// A device that stopped answering would hold these until the operating
/// system gives the connection up; it is dropped instead.
async fn close_session(
    channel: russh::Channel<client::Msg>,
    handle: client::Handle<Verifier>,
    jump: Option<client::Handle<Verifier>>,
) {
    let _ = timeout(CLOSE_WAIT, async {
        let _ = channel.eof().await;
        let _ = handle
            .disconnect(Disconnect::ByApplication, "", "English")
            .await;
        if let Some(jump) = jump {
            let _ = jump
                .disconnect(Disconnect::ByApplication, "", "English")
                .await;
        }
    })
    .await;
}

/// The jump server's half of [`Device::connect_engine_through`]: its
/// connection within the connect timeout, its banner and key exchange
/// within `patience` with its host key checked against `store` before its
/// own login is sent, and the login within the auth timeout. The
/// connection is handed back for [`open_tunnel`] to ask a tunnel of; it
/// must be held as long as the device's session is.
async fn open_jump(
    host: &str,
    options: &SshOptions,
    bastion: &Bastion,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    config: Arc<client::Config>,
    patience: Duration,
    say: &impl Fn(SshProgress),
) -> Result<client::Handle<Verifier>, SshError> {
    let via = bastion.host.as_str();
    let hop = |reason: String| SshError::Hop {
        host: host.to_string(),
        via: via.to_string(),
        reason,
    };
    crate::say!(
        crate::debuglog::Area::Ssh,
        "{host}: through the jump server {via}:{}, connecting with the jump server's own login",
        bastion.port,
    );
    let rejection = Arc::new(std::sync::Mutex::new(None));
    let verifier = Verifier {
        host: via.to_string(),
        port: bastion.port,
        store,
        rejection: Arc::clone(&rejection),
        negotiated: Default::default(),
        windows: None,
    };
    let stream = match timeout(
        options.connect_timeout,
        tokio::net::TcpStream::connect((via, bastion.port)),
    )
    .await
    {
        Err(_) => {
            return Err(hop(format!(
                "the jump server did not answer on port {} within {}s",
                bastion.port,
                options.connect_timeout.as_secs()
            )))
        }
        Ok(Err(e)) => {
            return Err(hop(format!(
                "the jump server could not be reached on port {}: {e}",
                bastion.port
            )))
        }
        Ok(Ok(s)) => s,
    };
    let _ = stream.set_nodelay(true);
    let mut handle = match timeout(patience, client::connect_stream(config, stream, verifier)).await
    {
        Err(_) => {
            return Err(hop(format!(
                "the jump server did not finish the SSH key exchange within {}s",
                patience.as_secs()
            )))
        }
        Ok(Err(e)) => {
            // Its key differed from the one remembered: said as that, and
            // nothing was sent to it.
            if let Some(why) = rejection.lock().unwrap().take() {
                return Err(SshError::HostKeyChanged(why));
            }
            return Err(hop(format!("the jump server's SSH did not open: {e}")));
        }
        Ok(Ok(h)) => h,
    };
    crate::say!(
        crate::debuglog::Area::Ssh,
        "{host}: the jump server {via}'s host key accepted"
    );
    say(SshProgress::Authenticating {
        host: via.to_string(),
    });
    match timeout(
        options.auth_timeout,
        authenticate(&mut handle, via, &bastion.credentials, say),
    )
    .await
    {
        Err(_) => {
            return Err(hop(format!(
                "the jump server's login was not completed within {}s",
                options.auth_timeout.as_secs()
            )))
        }
        Ok(Err(SshError::AuthFailed { .. })) => {
            return Err(hop("the jump server refused its own login".into()))
        }
        Ok(Err(e)) => {
            return Err(hop(format!(
                "the jump server's login did not complete: {e}"
            )))
        }
        Ok(Ok(())) => {}
    }
    Ok(handle)
}

/// A `direct-tcpip` channel to `host` on `options.port`, asked of the jump
/// server `via` over its connection `jump` and granted within `patience`:
/// a stream for the device's own session to run in.
async fn open_tunnel(
    host: &str,
    options: &SshOptions,
    jump: &client::Handle<Verifier>,
    via: &str,
    patience: Duration,
) -> Result<russh::ChannelStream<client::Msg>, SshError> {
    let hop = |reason: String| SshError::Hop {
        host: host.to_string(),
        via: via.to_string(),
        reason,
    };
    let tunnel = match timeout(
        patience,
        jump.channel_open_direct_tcpip(host, u32::from(options.port), "127.0.0.1", 0),
    )
    .await
    {
        Err(_) => {
            return Err(hop(format!(
                "the jump server did not answer the request for a tunnel to port {} within {}s",
                options.port,
                patience.as_secs()
            )))
        }
        Ok(Err(e)) => {
            return Err(hop(format!(
                "the jump server would not open a tunnel to port {}: {e}",
                options.port
            )))
        }
        Ok(Ok(channel)) => channel,
    };
    crate::say!(
        crate::debuglog::Area::Ssh,
        "{host}: tunnel to port {} open through {via}",
        options.port,
    );
    Ok(tunnel.into_stream())
}

/// How long a device may take over each part of signing in, where nobody
/// says otherwise: its banner, the key exchange, its first prompt.
pub const SIGN_IN_WAIT: Duration = Duration::from_secs(30);

/// The wait in force, in milliseconds.
static WAIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(30_000);

/// Sets how long every session opened from now on waits for a slow device.
pub fn set_sign_in_wait(wait: Duration) {
    let ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
    WAIT.store(ms, std::sync::atomic::Ordering::Relaxed);
}

/// The wait in force ([`SIGN_IN_WAIT`] until another is set).
pub fn sign_in_wait() -> Duration {
    Duration::from_millis(WAIT.load(std::sync::atomic::Ordering::Relaxed))
}

/// A connection that remembers whether anything has come down it.
struct Heard {
    stream: tokio::net::TcpStream,
    any: Arc<std::sync::atomic::AtomicBool>,
}

impl tokio::io::AsyncRead for Heard {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let done = std::pin::Pin::new(&mut self.stream).poll_read(cx, buf);
        if buf.filled().len() > before {
            self.any.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        done
    }
}

impl tokio::io::AsyncWrite for Heard {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        data: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.stream).poll_write(cx, data)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// A TCP connection to `host` within `connect` and the handshake on it: a
/// device that has said nothing at all within `silent` is given up
/// on, and one that has begun to answer has as long again, and never less
/// than [`SIGN_IN_WAIT`]. What came of the two is the inner result; the outer
/// one is a device that did not answer in time.
pub(crate) async fn handshaken<H>(
    host: &str,
    port: u16,
    (connect, silent): (Duration, Duration),
    config: Arc<client::Config>,
    verifier: H,
) -> Result<Result<client::Handle<H>, russh::Error>, SshError>
where
    H: client::Handler<Error = russh::Error> + Send + 'static,
{
    let late = |timeout| SshError::ConnectTimeout {
        host: host.to_string(),
        timeout,
    };
    let stream = match timeout(connect, tokio::net::TcpStream::connect((host, port))).await {
        Err(_) => return Err(late(connect)),
        Ok(Err(e)) => return Ok(Err(russh::Error::IO(e))),
        Ok(Ok(s)) => s,
    };
    let _ = stream.set_nodelay(true);
    let any = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let heard = Heard {
        stream,
        any: Arc::clone(&any),
    };
    let mut shaking = Box::pin(client::connect_stream(config, heard, verifier));
    if let Ok(done) = timeout(silent, &mut shaking).await {
        return Ok(done);
    }
    if !any.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(late(silent));
    }
    let more = silent.max(SIGN_IN_WAIT);
    timeout(more, shaking)
        .await
        .map_err(|_| late(silent + more))
}

/// One connection to `host` and its SSH banner and key exchange within
/// `wait`, the host key checked by `verifier`: down a tunnel asked of the
/// jump server (`tunnel`: its connection and its name), or over a TCP
/// connection made within the connect timeout. What the handshake itself
/// came to is the inner result; a connection or a tunnel that could not be
/// made, and a handshake that did not finish in time, are the outer one.
async fn key_exchange(
    host: &str,
    options: &SshOptions,
    tunnel: Option<(&client::Handle<Verifier>, &str)>,
    config: Arc<client::Config>,
    verifier: Verifier,
    wait: Duration,
) -> Result<Result<client::Handle<Verifier>, russh::Error>, SshError> {
    let unanswered = || SshError::Unanswered {
        host: host.to_string(),
        what: "the SSH banner and key exchange",
        wait,
    };
    if let Some((jump, via)) = tunnel {
        let stream = open_tunnel(host, options, jump, via, wait).await?;
        return timeout(wait, client::connect_stream(config, stream, verifier))
            .await
            .map_err(|_| unanswered());
    }
    let stream = match timeout(
        options.connect_timeout,
        tokio::net::TcpStream::connect((host, options.port)),
    )
    .await
    {
        Err(_) => {
            return Err(SshError::ConnectTimeout {
                host: host.to_string(),
                timeout: options.connect_timeout,
            })
        }
        Ok(Err(source)) => {
            return Err(SshError::Connect {
                host: host.to_string(),
                port: options.port,
                source,
            })
        }
        Ok(Ok(s)) => s,
    };
    let _ = stream.set_nodelay(true);
    timeout(wait, client::connect_stream(config, stream, verifier))
        .await
        .map_err(|_| unanswered())
}

/// A connection that could not be made, said as that: refused or
/// unreachable is a device with nothing listening for SSH, which is what
/// SSH-then-telnet falls back on, and not a fault of the protocol. A
/// connection made and then reset or closed during the handshake has an
/// SSH server behind it, and stays a fault of the protocol.
fn not_connected(host: &str, port: u16, e: russh::Error) -> SshError {
    use std::io::ErrorKind::*;
    match e {
        russh::Error::IO(source)
            if matches!(
                source.kind(),
                ConnectionRefused
                    | HostUnreachable
                    | NetworkUnreachable
                    | AddrNotAvailable
                    | TimedOut
            ) =>
        {
            SshError::Connect {
                host: host.to_string(),
                port,
                source,
            }
        }
        source => SshError::Protocol {
            host: host.to_string(),
            source,
        },
    }
}

/// The keys of a reply as a person would say them, for a log line: `y`
/// and Enter, a space, Enter. A byte that is no printable character is
/// written as its number.
fn keys_in_words(keys: &[u8]) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut typed = String::new();
    let flush = |typed: &mut String, words: &mut Vec<String>| {
        if !typed.is_empty() {
            words.push(format!("`{typed}`"));
            typed.clear();
        }
    };
    let mut i = 0;
    while i < keys.len() {
        let key = keys[i];
        let word = match key {
            b'\r' | b'\n' => {
                // A carriage return and its line feed are one key.
                if key == b'\r' && keys.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                Some("Enter".to_string())
            }
            b' ' if typed.is_empty() => Some("a space".to_string()),
            0x20..=0x7e => {
                typed.push(key as char);
                None
            }
            other => Some(format!("byte {other}")),
        };
        if let Some(word) = word {
            flush(&mut typed, &mut words);
            words.push(word);
        }
        i += 1;
    }
    flush(&mut typed, &mut words);
    if words.is_empty() {
        return "nothing".to_string();
    }
    words.join(" and ")
}

/// A PTY size a device will accept.
///
/// A terminal that has not been laid out yet reports zero columns, and a
/// zero-width PTY makes some devices wrap every line at column one; an absurd
/// width makes others refuse the request outright. Pure, so the clamping is
/// tested without a device.
pub fn sane_size(cols: u32, rows: u32) -> (u32, u32) {
    (cols.clamp(20, 500), rows.clamp(5, 200))
}

/// Which method to lead with, given what the server advertised after a
/// `none` query. Separated so the decision is testable without a server.
///
/// The order matters more than it looks: a hardened IOS-XE box configured
/// `ip ssh server algorithm authentication keyboard` does not merely refuse
/// a password attempt — it tears the session down, and the fallback that
/// would have worked never gets to run ("Channel send error"). So
/// password is only attempted when the server says it takes passwords; a
/// server that advertises nothing gets keyboard-interactive, which every
/// Cisco and Fortinet in the lab answers.
fn password_first(advertised: &russh::MethodSet) -> bool {
    advertised.contains(&russh::MethodKind::Password)
}

/// Whether keyboard-interactive is still to be tried once the server has
/// answered the password method with a failure: `remaining` is what it
/// says can go on, `partial` that it took the password and wants more.
///
/// A password the server refused is not given to it a second time under
/// another method's name: each submission is a failed login on the
/// account, and an account that locks after a few is locked twice as
/// fast. So keyboard-interactive follows only where the password was not
/// what was refused: the server took it and asks for a second factor
/// (`partial`), or it no longer lists the password method at all, which
/// is how a server says that method is not the one it takes.
fn keyboard_interactive_follows(remaining: &russh::MethodSet, partial: bool) -> bool {
    remaining.contains(&russh::MethodKind::KeyboardInteractive)
        && (partial || !remaining.contains(&russh::MethodKind::Password))
}

/// Whether a server that listed the ways it takes a login left out both
/// that carry a password: the password method and keyboard-interactive.
/// A server that listed nothing has said nothing, and is asked.
fn takes_no_password(advertised: &russh::MethodSet) -> bool {
    !advertised.is_empty()
        && !advertised.contains(&russh::MethodKind::Password)
        && !advertised.contains(&russh::MethodKind::KeyboardInteractive)
}

/// The methods a server listed, as it names them.
fn methods_named(advertised: &russh::MethodSet) -> String {
    advertised
        .iter()
        .map(String::from)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Ask, then answer: a `none` query learns the advertised methods, then
/// password and keyboard-interactive are tried in the order the server can
/// survive. Both exist because devices differ about which one they offer for
/// the same credentials, and Duo lives on keyboard-interactive. A password
/// the server refused is submitted once ([`keyboard_interactive_follows`]).
pub(crate) async fn authenticate(
    handle: &mut client::Handle<Verifier>,
    host: &str,
    credentials: &Credentials,
    say: &impl Fn(SshProgress),
) -> Result<(), SshError> {
    authenticate_answering(handle, host, credentials, say, &[]).await
}

/// [`authenticate`], answering a notice the device puts as a question in
/// the keyboard-interactive exchange with the answer of the one of
/// `banners` whose text the question holds.
async fn authenticate_answering(
    handle: &mut client::Handle<Verifier>,
    host: &str,
    credentials: &Credentials,
    say: &impl Fn(SshProgress),
    banners: &[BannerAnswer],
) -> Result<(), SshError> {
    let protocol = |e: russh::Error| SshError::Protocol {
        host: host.to_string(),
        source: e,
    };

    let advertised = match handle
        .authenticate_none(&credentials.username)
        .await
        .map_err(protocol)?
    {
        russh::client::AuthResult::Success => return Ok(()),
        russh::client::AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods,
    };

    // The password went to the server by the password method, whatever
    // came of it.
    let mut password_submitted = false;
    if password_first(&advertised) {
        password_submitted = true;
        match handle
            .authenticate_password(&credentials.username, credentials.password.expose())
            .await
            .map_err(protocol)?
        {
            russh::client::AuthResult::Success => return Ok(()),
            russh::client::AuthResult::Failure {
                remaining_methods,
                partial_success,
            } => {
                if !keyboard_interactive_follows(&remaining_methods, partial_success) {
                    return Err(SshError::AuthFailed {
                        host: host.to_string(),
                    });
                }
            }
        }
    }

    // A server that says which ways it takes, and names neither a
    // password nor questions to answer, is not sent a login it has said
    // it will not read; one that names nothing is still asked.
    if !password_submitted && takes_no_password(&advertised) {
        return Err(SshError::NoPasswordLogin {
            host: host.to_string(),
            offered: methods_named(&advertised),
        });
    }

    let mut response = handle
        .authenticate_keyboard_interactive_start(&credentials.username, None)
        .await
        .map_err(protocol)?;

    // Bounded so a device that keeps asking cannot spin here forever. Real
    // exchanges are two or three rounds: password, then the Duo wait.
    let mut password_given = false;
    let mut first_round = true;
    for _ in 0..8 {
        match response {
            KeyboardInteractiveAuthResponse::Success => return Ok(()),
            KeyboardInteractiveAuthResponse::Failure { .. } => {
                return Err(SshError::AuthFailed {
                    host: host.to_string(),
                })
            }
            KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                let answers = answers_to(
                    &name,
                    &instructions,
                    &prompts,
                    first_round && !password_submitted,
                    banners,
                );
                first_round = false;
                // The password asked for a second time has been refused:
                // that is how a device retries inside the exchange. Given
                // again at every ask, one stale login was eight failed
                // attempts on one device, enough to lock the account.
                let asks_password = answers.contains(&Answer::Password);
                if asks_password && password_given {
                    return Err(SshError::AuthFailed {
                        host: host.to_string(),
                    });
                }
                password_given |= asks_password;
                // A request with no prompts is the server talking, not asking:
                // with push-only Duo this is "a push has been sent". The
                // correct reply is an empty response, and then more waiting.
                let replies: Vec<String> = answers
                    .iter()
                    .zip(prompts.iter())
                    .map(|(answer, asked)| match answer {
                        Answer::Password => credentials.password.expose().to_string(),
                        Answer::Banner => notice_held(&asked.prompt, banners)
                            .map(|b| b.answer.clone())
                            .unwrap_or_default(),
                        // Anything else is the second factor. Push-only
                        // means there is nothing to type; an empty answer
                        // is what triggers the push in an autopush setup.
                        Answer::Nothing => String::new(),
                    })
                    .collect();

                let waiting = prompts.is_empty() || answers.contains(&Answer::Nothing);
                if waiting {
                    let message = second_factor_message(&instructions);
                    say(SshProgress::AwaitingSecondFactor {
                        host: host.to_string(),
                        message,
                    });
                }

                response = handle
                    .authenticate_keyboard_interactive_respond(replies)
                    .await
                    .map_err(protocol)?;
            }
        }
    }

    Err(SshError::AuthFailed {
        host: host.to_string(),
    })
}

/// What one keyboard-interactive prompt is answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// The account's password.
    Password,
    /// The answer to a notice the device has accepted at the login
    /// ([`BannerAnswer`]).
    Banner,
    /// Nothing: a second factor, which is approved somewhere else.
    Nothing,
}

/// How the prompts of one keyboard-interactive round are answered, one
/// answer for each prompt in order.
///
/// - A prompt that holds the text of one of `banners` gets that one's
///   answer, and never the password, whatever else it says.
/// - A prompt worded as asking for the password gets the password
///   ([`looks_like_password`]).
/// - `unworded` is for the first round of a login in which the password
///   has not been sent at all: a server that takes only this method and
///   asks in other words (a translated prompt, `Response:`, a prompt an
///   administrator wrote) is then given the password, when the round is
///   one prompt, the prompt hides what is typed, and neither it nor the
///   round's name or instructions name a second factor or ask a yes or no.
///   Never in a later round, and never once the password has been sent.
/// - Anything else gets nothing.
fn answers_to(
    name: &str,
    instructions: &str,
    prompts: &[client::Prompt],
    unworded: bool,
    banners: &[BannerAnswer],
) -> Vec<Answer> {
    let mut answers: Vec<Answer> = prompts
        .iter()
        .map(|p| {
            if notice_held(&p.prompt, banners).is_some() {
                Answer::Banner
            } else if looks_like_password(&p.prompt) {
                Answer::Password
            } else {
                Answer::Nothing
            }
        })
        .collect();
    if let ([only], [answer]) = (prompts, answers.as_mut_slice()) {
        let secret_asked_in_other_words = unworded
            && *answer == Answer::Nothing
            && !only.echo
            && ![name, instructions, only.prompt.as_str()]
                .iter()
                .any(|said| names_second_factor(said) || asks_yes_or_no(said));
        if secret_asked_in_other_words {
            *answer = Answer::Password;
        }
    }
    answers
}

/// The one of `banners` whose text `prompt` holds, whatever the case of
/// its letters: the first that does. An empty text is held by no prompt.
fn notice_held<'a>(prompt: &str, banners: &'a [BannerAnswer]) -> Option<&'a BannerAnswer> {
    let prompt = prompt.to_lowercase();
    banners.iter().find(|b| {
        let wanted = b.prompt.trim().to_lowercase();
        !wanted.is_empty() && prompt.contains(&wanted)
    })
}

/// Whether a challenge names a second factor: a passcode, a token, a
/// one-time code, a key, a push, a choice among them, or a product that
/// gives one. What names one is never answered with the password.
///
/// Some of the words count wherever they stand, inside a product's name
/// as well: `FortiToken` holds `token`, `YubiKey` and `passkey` hold
/// `key`, `TOTP` holds `otp`, and a passphrase is not the account's
/// password. A prompt taken for a second factor by mistake gets nothing,
/// as every prompt in other words did before; one taken for the password
/// by mistake is given it.
fn names_second_factor(said: &str) -> bool {
    const WORDS: [&str; 26] = [
        "passcode",
        "passcodes",
        "code",
        "push",
        "option",
        "options",
        "duo",
        "pin",
        "factor",
        "verification",
        "verify",
        "authenticator",
        "securid",
        "challenge",
        "sms",
        "phone",
        "mfa",
        "2fa",
        "yubico",
        "authy",
        "okta",
        "rsa",
        "vip",
        "tan",
        "security",
        "oath",
    ];
    const PARTS: [&str; 7] = [
        "passcode", "one-time", "one time", "token", "otp", "key", "phrase",
    ];
    let said = said.to_lowercase();
    // A keyboard is not a key: the method's own name, where a server
    // gives it as the round's, names no second factor.
    let without_keyboard = said.replace("keyboard", " ");
    said.split(|c: char| !c.is_alphanumeric())
        .any(|word| WORDS.contains(&word))
        || PARTS.iter().any(|part| without_keyboard.contains(part))
}

/// Whether a challenge asks for agreement or a choice and not for a
/// secret: a notice to accept, a yes or no, a key to press.
fn asks_yes_or_no(said: &str) -> bool {
    const WORDS: [&str; 10] = [
        "yes",
        "no",
        "accept",
        "agree",
        "acknowledge",
        "continue",
        "proceed",
        "press",
        "confirm",
        "y",
    ];
    let said = said.to_lowercase();
    said.contains('?')
        || said
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| WORDS.contains(&word))
}

/// The tail of what a device sent, for a login that never reached a prompt.
///
/// **Only for the login read.** `command` is `None` there, and the buffer is a
/// banner. For a real command the buffer can be a running-config, and putting
/// that in an error message would scatter secrets through logs and screenshots
/// — so a command timeout says nothing about content, exactly as
/// before.
///
/// Control characters are rendered rather than emitted, so a banner full of
/// escape sequences reads as text instead of redrawing the terminal it is
/// printed in.
/// Keeps the login stream, up to a point.
///
/// Bounded because a device that floods rather than prompting would otherwise
/// fill memory while the loop waits for its timeout. A quarter of a megabyte
/// is far more than any login banner and far less than any running-config.
fn record_login(sink: &Option<Arc<std::sync::Mutex<Vec<u8>>>>, data: &[u8]) {
    const CAP: usize = 256 * 1024;
    let Some(sink) = sink else { return };
    let Ok(mut kept) = sink.lock() else { return };
    let room = CAP.saturating_sub(kept.len());
    if room > 0 {
        kept.extend_from_slice(&data[..data.len().min(room)]);
    }
}

fn last_seen_for(command: Option<&str>, buffer: &str) -> String {
    if command.is_some() {
        return String::new();
    }
    let tail: String = buffer
        .chars()
        .rev()
        .take(300)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let shown: String = tail
        .chars()
        .map(|c| match c {
            '\n' => '\n',
            c if c.is_control() => '·',
            c => c,
        })
        .collect();
    let shown = shown.trim();
    if shown.is_empty() {
        " — the device sent nothing at all".to_string()
    } else {
        format!(" — it had sent:\n{shown}")
    }
}

/// Whether the device is waiting for a password: the line it is still
/// writing names one and ends in a colon. A finished line that mentions a
/// password is something said, not something asked.
pub(crate) fn waits_for_password(buffer: &str) -> bool {
    let line = buffer.rsplit('\n').next().unwrap_or("");
    let line = crate::cli::visible_text(line).trim().to_ascii_lowercase();
    line.contains("password") && line.ends_with(':')
}

/// Whether a challenge is asking for the account password rather than a second
/// factor.
fn looks_like_password(prompt: &str) -> bool {
    let p = prompt.to_ascii_lowercase();
    p.contains("password") && !p.contains("passcode")
}

/// What to show while a push is outstanding.
///
/// The device's own instruction text is used when there is one, because it
/// names the service and is more use than anything invented here. Otherwise a
/// sentence that tells the user to go and look at their phone, which is the
/// entire job of this message.
fn second_factor_message(instructions: &str) -> String {
    let trimmed = instructions.trim();
    if trimmed.is_empty() {
        "Waiting for second-factor approval — approve the push on your phone.".to_string()
    } else {
        format!("{trimmed} — approve the push on your phone.")
    }
}

/// An interactive shell on `target`, reached through `via`.
///
/// For a device this machine cannot route to and one of its neighbours can.
/// Logs in to `via` with the first of `logins` it accepts, works out from
/// what `via` says it is how that device spells its own `ssh`, runs it to
/// `target` with the same login, and hands the channel over as an ordinary
/// [`Shell`] sized `cols` by `rows`. Returns the shell, the name the far
/// device's prompt gave, and which of `logins` it was — every one before it
/// was offered to `via` and refused.
///
/// The hop is the crawl's own ([`Device::hop_to`]'s state machine): the
/// fingerprint question is answered, the password is typed only at the far
/// device's own prompt and never logged. A jump made through real OpenSSH
/// writes nothing to that host's `known_hosts`. Nothing is changed on the
/// far device — its paging is left as it was found, because the session is
/// a person's.
///
/// `options.port` is the port of `via`, the device dialled from here;
/// `target_port` the one `target` answers on, typed with the command. A
/// `via` whose client is not known to take a port is not asked to reach a
/// target on another than 22, since what it reached would not be it.
#[allow(clippy::too_many_arguments)]
pub async fn open_shell_through(
    via: &str,
    logins: &[Credentials],
    target: &str,
    target_port: u16,
    options: SshOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    cols: u32,
    rows: u32,
    progress: Option<mpsc::Sender<SshProgress>>,
) -> Result<(Shell, String, usize), SshError> {
    use crate::dialect::{family_of, hop_dialect_for, Family};
    use crate::hop::HopDialect;

    // Before anything is dialled: a target that is not an address is not
    // going to be typed on the device passed through, whoever gets in.
    if let Err(reason) = crate::hop::check_words("user", target) {
        return Err(SshError::Hop {
            host: target.to_string(),
            via: via.to_string(),
            reason: reason.to_string(),
        });
    }

    let mut rejected = None;
    let mut found = None;
    for (taken, login) in logins.iter().enumerate() {
        match Device::connect_as(
            via,
            login,
            options.clone(),
            Arc::clone(&store),
            progress.clone(),
            Login::Person,
            None,
            None,
            None,
        )
        .await
        {
            Ok(device) => {
                found = Some((device, login, taken));
                break;
            }
            Err(e @ SshError::AuthFailed { .. }) => rejected = Some(e),
            Err(e) => return Err(e),
        }
    }
    let Some((mut device, login, taken)) = found else {
        return Err(rejected.unwrap_or(SshError::AuthFailed {
            host: via.to_string(),
        }));
    };

    let refuse = |reason: &str| SshError::Hop {
        host: target.to_string(),
        via: via.to_string(),
        reason: reason.to_string(),
    };
    let banner = device.banner().await;
    let family = banner.as_deref().map(family_of).unwrap_or(Family::Generic);
    // A device that names no platform and draws a `$` is a Linux host, and
    // its client is OpenSSH.
    let dialect = if family == Family::Generic && device.prompt.text.trim_end().ends_with('$') {
        Some(HopDialect::OpenSsh)
    } else {
        hop_dialect_for(family)
    };
    let Some(dialect) = dialect else {
        device.close().await;
        return Err(refuse(
            "that device has no ssh client to reach another device with",
        ));
    };

    let client = banner
        .as_deref()
        .map(crate::dialect::ssh_client_of)
        .unwrap_or_default();
    let Some(command) = dialect.ssh_command_to(&login.username, target, target_port, client) else {
        device.close().await;
        return Err(refuse(&format!(
            "its SSH is on port {target_port}, and that device's ssh client is not known to take a port, so nothing was typed there"
        )));
    };
    if let Err(e) = device
        .hop_into(
            command,
            // A person asked for the device on this port: whatever answers
            // on 22 at the same address is not tried in its place.
            22,
            &login.username,
            target,
            &login.password,
            progress.as_ref(),
        )
        .await
    {
        device.close().await;
        return Err(e);
    }
    let landed = device.prompt.hostname.clone();
    let mut shell = device.into_shell();
    // The terminal that will draw it is not the size the login asked for.
    let _ = shell.resize(cols, rows).await;
    Ok((shell, landed, taken))
}

/// Puts the login a host accepted last time ahead of the others it is to be
/// offered, behind the first `kept`: the logins named for that very device,
/// which stay where a person put them.
///
/// Offering every login to every device in one order sends each device the
/// ones it refuses before the one it takes, on every run: slow, a line in
/// the device's own log each time, and on a device that locks an account
/// after a few failures a lockout. Nothing is added here: a login that is
/// not in `order` (deleted since, or no longer allowed on that host) is not
/// offered because it was accepted once. True when the remembered login is
/// one of those offered.
pub fn remembered_login_first<T>(
    order: &mut Vec<T>,
    kept: usize,
    remembered: impl Fn(&T) -> bool,
) -> bool {
    let Some(at) = order.iter().position(remembered) else {
        return false;
    };
    if at > kept {
        let login = order.remove(at);
        order.insert(kept, login);
    }
    true
}

/// How a host is named where the login it accepted is kept: its address
/// or its name, without regard to case.
pub fn login_memory_key(host: &str) -> String {
    host.trim().to_ascii_lowercase()
}

/// How the device answering at an address on a port is named there: two
/// boxes can answer on one address, each on its own port. SSH's own port
/// is not written, so what was kept before ports were reads as port 22.
pub fn login_memory_place(address: &str, port: u16) -> String {
    let address = login_memory_key(address);
    if address.is_empty() || port == 22 {
        address
    } else if address.contains(':') {
        format!("[{address}]:{port}")
    } else {
        format!("{address}:{port}")
    }
}

/// The address and port of a [`login_memory_place`]; port 22 where it
/// writes none.
pub fn read_memory_place(place: &str) -> (String, u16) {
    let read = match place.strip_prefix('[') {
        Some(v6) => v6.split_once("]:"),
        None => place.split_once(':').filter(|(_, p)| !p.contains(':')),
    };
    read.and_then(|(a, p)| Some((a.to_string(), p.parse().ok()?)))
        .unwrap_or_else(|| (place.to_string(), 22))
}

/// Where the login a device accepted is looked for, in order: under its
/// address and each port the job tries, in the order it tries them (SSH's
/// and then telnet's, where telnet may stand in); for telnet's own port,
/// under the address alone, where it was kept before ports were; then under
/// the name it goes by, which is the same device reached on another of its
/// addresses.
pub fn login_memory_places(address: &str, ports: &[u16], name: Option<&str>) -> Vec<String> {
    let mut places: Vec<String> = Vec::new();
    let by_port = ports.iter().map(|p| login_memory_place(address, *p));
    let before_ports = ports.contains(&23).then(|| login_memory_key(address));
    for place in by_port
        .chain(before_ports)
        .chain(name.map(login_memory_key))
    {
        if !place.is_empty() && !places.contains(&place) {
            places.push(place);
        }
    }
    places
}

/// What came of offering one host its logins.
#[derive(Clone, Debug)]
pub struct LoginOutcome {
    /// The address it was reached on.
    pub address: String,
    /// The port it was logged in to on, or offered its logins on.
    pub port: u16,
    /// Every port the job would try, in order: where what was remembered
    /// of the host was looked for.
    pub ports: Vec<u16>,
    /// The name it gave itself once logged in to; for one that refused
    /// every login, the name a neighbour gave it.
    pub name: Option<String>,
    /// The login it accepted. `None`: it refused every one offered.
    pub accepted: Option<Credentials>,
    /// The login it accepted last time was offered and it took another, or
    /// none: what was remembered of it no longer holds.
    pub remembered_refused: bool,
}

/// The logins hosts accepted on an earlier run, for a run to offer each its
/// own first, and where the run says which login each host accepts now.
///
/// Holds opened logins only for the length of a run, as the run's other
/// logins are held; what is kept between runs is a reference, and is the
/// caller's to keep.
#[derive(Clone, Default)]
pub struct RememberedLogins {
    by_host: Arc<std::collections::HashMap<String, Credentials>>,
    heard: Option<mpsc::UnboundedSender<LoginOutcome>>,
}

impl std::fmt::Debug for RememberedLogins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RememberedLogins({} hosts)", self.by_host.len())
    }
}

impl RememberedLogins {
    /// `by_host`: the login each [`login_memory_place`] or name accepted
    /// last time. What
    /// each host accepts on this run is sent to the receiver.
    pub fn new(
        by_host: impl IntoIterator<Item = (String, Credentials)>,
    ) -> (RememberedLogins, mpsc::UnboundedReceiver<LoginOutcome>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let by_host = by_host
            .into_iter()
            .map(|(host, login)| (login_memory_key(&host), login))
            .collect();
        (
            RememberedLogins {
                by_host: Arc::new(by_host),
                heard: Some(tx),
            },
            rx,
        )
    }

    /// The login the device at `address` accepted last time on one of
    /// `ports`, those the job tries in their order; failing that, the one
    /// the device a neighbour calls `name` accepted, which is the same
    /// device reached on another of its addresses.
    pub fn of(&self, address: &str, ports: &[u16], name: Option<&str>) -> Option<&Credentials> {
        login_memory_places(address, ports, name)
            .iter()
            .find_map(|place| self.by_host.get(place))
    }

    /// One host's turn: `order`, the logins it is about to be offered,
    /// with the one it accepted last time moved ahead of the others, behind
    /// the first `kept`. `ports`: those the job tries, in order. What comes
    /// of the offer is said on what is returned.
    pub fn offer(
        &self,
        (address, ports): (&str, &[u16]),
        name: Option<&str>,
        order: &mut Vec<&Credentials>,
        kept: usize,
    ) -> LoginOffer {
        let remembered = self
            .of(address, ports, name)
            .filter(|last| remembered_login_first(order, kept, |c| same_login(c, last)))
            .cloned();
        LoginOffer {
            address: address.to_string(),
            ports: ports.to_vec(),
            name: tidy_name(name),
            remembered,
            heard: self.heard.clone(),
        }
    }
}

fn tidy_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

/// One host being offered its logins: whether the one it accepted last
/// time leads them, and where the one it accepts now is said.
pub struct LoginOffer {
    address: String,
    ports: Vec<u16>,
    name: Option<String>,
    /// The login it accepted last time, when it is one of those offered.
    remembered: Option<Credentials>,
    heard: Option<mpsc::UnboundedSender<LoginOutcome>>,
}

impl LoginOffer {
    /// Whether the login this host accepted last time is offered ahead of
    /// the others.
    pub fn remembered_first(&self) -> bool {
        self.remembered.is_some()
    }

    /// Says that the host, which calls itself `name`, accepted `login` on
    /// `port`, which is telnet's where SSH did not answer.
    pub fn accepted(&self, name: &str, port: u16, login: &Credentials) {
        self.say(LoginOutcome {
            address: self.address.clone(),
            port,
            ports: self.ports.clone(),
            name: tidy_name(Some(name)),
            accepted: Some(login.clone()),
            remembered_refused: self
                .remembered
                .as_ref()
                .is_some_and(|last| !same_login(last, login)),
        });
    }

    /// Says that the host refused every login it was offered.
    pub fn refused(&self) {
        self.say(LoginOutcome {
            address: self.address.clone(),
            port: self.ports.first().copied().unwrap_or(22),
            ports: self.ports.clone(),
            name: self.name.clone(),
            accepted: None,
            remembered_refused: self.remembered.is_some(),
        });
    }

    fn say(&self, outcome: LoginOutcome) {
        if let Some(heard) = &self.heard {
            let _ = heard.send(outcome);
        }
    }
}

/// Whether two logins are the same account with the same password, which
/// is what a device is never sent twice.
pub fn same_login(a: &Credentials, b: &Credentials) -> bool {
    a.username == b.username && a.password.expose() == b.password.expose()
}

/// Says in the debug log which of a job's logins a host is about to be
/// offered: its place among them, and nothing of the login itself. A user
/// name is not a secret, but it is half of a login, and the log is a file
/// made to be sent to somebody.
pub fn say_login_offered(host: &str, place: usize, of: usize) {
    crate::say!(
        crate::debuglog::Area::Ssh,
        "{host}: login {place} of {of} offered"
    );
}

/// What kind of login a job runs with, for the debug log: `saved` for one
/// kept in the vault, otherwise one typed by hand for this job. `others`:
/// how many more saved logins it falls back to.
pub fn say_login_kind(job: &str, saved: bool, others: usize) {
    crate::say!(
        crate::debuglog::Area::Ssh,
        "{job}: its login is {}; {others} other saved login(s) to fall back to",
        if saved {
            "a saved login"
        } else {
            "a login typed by hand"
        }
    );
}

/// Logs in with the first of `logins` the device accepts, and says which.
///
/// Only a rejected login moves on to the next. A device that cannot be
/// reached, or whose host key has changed, fails the same way for every
/// login, and trying the rest would multiply the wait and, on an account
/// policy that locks, do real harm. When every login is refused the error
/// is the last refusal.
pub async fn connect_first_accepted(
    host: &str,
    logins: &[Credentials],
    options: SshOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    progress: Option<mpsc::Sender<SshProgress>>,
) -> Result<(Device, usize), SshError> {
    let mut rejected = None;
    for (i, login) in logins.iter().enumerate() {
        say_login_offered(host, i + 1, logins.len());
        match Device::connect(
            host,
            login,
            options.clone(),
            Arc::clone(&store),
            progress.clone(),
        )
        .await
        {
            Ok(device) => return Ok((device, i)),
            Err(e @ SshError::AuthFailed { .. }) => rejected = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(rejected.unwrap_or_else(|| SshError::AuthFailed {
        host: host.to_string(),
    }))
}

/// [`connect_first_accepted`] for a device that may ask for the login
/// again in its shell ([`Device::connect_answering_shell_login`]).
pub async fn connect_first_accepted_answering_shell_login(
    host: &str,
    logins: &[Credentials],
    options: SshOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
) -> Result<(Device, usize), SshError> {
    let mut rejected = None;
    for (i, login) in logins.iter().enumerate() {
        say_login_offered(host, i + 1, logins.len());
        match Device::connect_answering_shell_login(
            host,
            login,
            options.clone(),
            Arc::clone(&store),
        )
        .await
        {
            Ok(device) => return Ok((device, i)),
            Err(e @ SshError::AuthFailed { .. }) => rejected = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(rejected.unwrap_or_else(|| SshError::AuthFailed {
        host: host.to_string(),
    }))
}

/// `connect_first_accepted` for an interactive shell.
#[allow(clippy::too_many_arguments)]
pub async fn open_shell_first_accepted(
    host: &str,
    logins: &[Credentials],
    options: SshOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    cols: u32,
    rows: u32,
    progress: Option<mpsc::Sender<SshProgress>>,
) -> Result<(Shell, usize), SshError> {
    let mut rejected = None;
    for (i, login) in logins.iter().enumerate() {
        say_login_offered(host, i + 1, logins.len());
        match Shell::open(
            host,
            login,
            options.clone(),
            Arc::clone(&store),
            cols,
            rows,
            progress.clone(),
        )
        .await
        {
            Ok(shell) => return Ok((shell, i)),
            Err(e @ SshError::AuthFailed { .. }) => rejected = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(rejected.unwrap_or_else(|| SshError::AuthFailed {
        host: host.to_string(),
    }))
}

/// The next command to send at login to turn paging off, or `None` when
/// there is nothing (more) to send. `prompt` is the one the device drew,
/// `sent` what has been sent for this so far, each with its reply.
///
/// This runs before anything has said what the platform is, so there are
/// three spellings: `terminal length 0`; `set cli pager off` when PAN-OS
/// refused that, in words that are its own; and `no page` when another
/// refused it, which is what ArubaOS-Switch wants. Without it every long capture on
/// that switch was paged and answered a screen at a time. Sending the
/// second only when the first was refused keeps a Cisco from being asked
/// twice.
///
/// Some kinds of device have neither and are not sent them, since each is
/// a refused command in the device's own log on every login:
/// - FortiOS, known by its prompt before anything is sent. Its paging is
///   a saved setting a reading session leaves alone; each page is answered.
/// - A Unix shell, known once it answers the first that it has no such
///   program. It does not page, and has no `no page` either.
/// - A family that refuses the first in words of its own
///   ([`refusal_is_another_family_s`]): the second spelling is no command
///   of theirs either.
fn next_paging_command(
    prompt: &crate::cli::Prompt,
    sent: &[(String, Result<String, String>)],
) -> Option<&'static str> {
    if crate::cli::is_fortios_prompt(prompt) {
        return None;
    }
    match sent {
        [] => Some("terminal length 0"),
        // Before the general refusal: PAN-OS has a spelling of its own, and
        // until it is sent a configuration longer than the terminal stops
        // at its first page and waits there for a key.
        [(_, Ok(reply))] if refusal_is_panos_s(reply) => Some("set cli pager off"),
        [(_, Ok(reply))]
            if crate::cli::command_was_rejected(reply).is_some()
                && crate::cli::shell_without_the_program(reply).is_none()
                && !refusal_is_another_family_s(reply) =>
        {
            Some("no page")
        }
        _ => None,
    }
}

/// Whether a refusal is PAN-OS's: it names the word it does not know, as a
/// PA-220 with 10.2 does ("Unknown command: terminal").
fn refusal_is_panos_s(reply: &str) -> bool {
    reply
        .lines()
        .take(5)
        .any(|l| l.trim().eq_ignore_ascii_case("unknown command: terminal"))
}

/// Whether a refusal is worded as a family words it that has no `no page`:
/// PAN-OS and Junos ("Unknown command", "Invalid syntax", "syntax error"),
/// Huawei, Comware and the small-business Cisco switches ("Unrecognized
/// command"), Gaia (`CLINFR…`), RouterOS ("bad command name"), a wireless
/// controller ("Incorrect usage"), FortiOS where its prompt did not say so
/// ("command parse error", "Unknown action", "Command fail. Return code"),
/// and an ASA, whose refusals begin `ERROR: %`.
///
/// These are the forms `cli::command_was_rejected` reads, by the family
/// each belongs to. How an ArubaOS-Switch words its refusal of `terminal
/// length 0` has not been captured from one, so the rule is not keyed on
/// that: every refusal that is none of these is still followed by
/// `no page`, as it was.
fn refusal_is_another_family_s(reply: &str) -> bool {
    reply.lines().take(5).any(|line| {
        let l = line.trim().to_ascii_lowercase();
        l.contains("unknown command")
            || l.contains("invalid syntax")
            || l.starts_with("syntax error")
            || l.contains("unrecognized command")
            || l.starts_with("clinfr")
            || l.contains("bad command name")
            || l.contains("incorrect usage")
            || l.starts_with("command parse error")
            || l.starts_with("unknown action")
            || l.starts_with("command fail. return code")
            || l.starts_with("ambiguous command")
            || l.starts_with("error: %")
    })
}

#[cfg(test)]
mod tests {
    /// A password is overwritten when its value is dropped, and printing
    /// one prints nothing of it.
    #[test]
    fn a_secret_is_wiped_when_dropped_and_never_printed() {
        fn wiped_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        wiped_on_drop::<super::Secret>();
        let secret = super::Secret::new("not-a-real-password");
        assert_eq!(format!("{secret:?}"), "Secret(***)");
        let login = super::Credentials {
            username: "fake-user".into(),
            password: secret.clone(),
            enable_password: Some(secret),
        };
        assert!(!format!("{login:?}").contains("not-a-real-password"));
    }

    /// What turns paging off is sent where a device may have it: never to
    /// a FortiOS prompt, the second spelling only after the first was
    /// refused, and not to a Unix shell that said it has no such program.
    #[test]
    fn paging_commands_are_sent_only_where_a_device_may_have_them() {
        let prompt = |text: &str| crate::cli::Prompt {
            text: text.to_string(),
            hostname: text.trim_end_matches(['#', '>', '$', ' ']).to_string(),
            enabled: true,
        };
        let sent = |reply: &str| vec![("terminal length 0".to_string(), Ok(reply.to_string()))];
        let next = super::next_paging_command;
        // A FortiGate and a FortiSwitch, with and without a VDOM in the prompt.
        for forti in ["FGT-LAB # ", "FGT-LAB (root) # ", "FSW-LAB $ "] {
            assert_eq!(next(&prompt(forti), &[]), None, "{forti}");
        }
        let ios = prompt("SW-LAB#");
        assert_eq!(next(&ios, &[]), Some("terminal length 0"));
        // Accepted: nothing more.
        assert_eq!(next(&ios, &sent("")), None);
        // Refused by a switch that spells it the other way.
        let refused = "% Invalid input detected at '^' marker.";
        assert_eq!(next(&ios, &sent(refused)), Some("no page"));
        // A shell with no such program has no `no page` either.
        for shell in [
            "-ash: terminal: not found",
            "-sh: terminal: not found",
            "bash: terminal: command not found",
        ] {
            assert!(crate::cli::command_was_rejected(shell).is_some(), "{shell}");
            assert_eq!(next(&prompt("SW-LAB#"), &sent(shell)), None, "{shell}");
        }
        // The first could not be sent at all: the second is not tried.
        let failed = vec![(
            "terminal length 0".to_string(),
            Err("timed out".to_string()),
        )];
        assert_eq!(next(&ios, &failed), None);
        // Both sent: nothing more, whatever the second said.
        let both = vec![
            ("terminal length 0".to_string(), Ok(refused.to_string())),
            ("no page".to_string(), Ok(refused.to_string())),
        ];
        assert_eq!(next(&ios, &both), None);
    }

    /// `no page` follows a refused `terminal length 0` only where the
    /// refusal does not name a family that has no `no page` either. Each
    /// of these used to be sent it: a second refused command in the
    /// device's own log on every login. The refusals are the forms
    /// `cli::command_was_rejected` reads, as each family's documentation
    /// and the simulated devices word them; none is a capture.
    #[test]
    fn the_second_paging_spelling_is_not_sent_to_a_family_that_has_neither() {
        let prompt = crate::cli::Prompt {
            text: "FW-LAB>".to_string(),
            hostname: "FW-LAB".to_string(),
            enabled: true,
        };
        let after = |reply: &str| {
            assert!(
                crate::cli::command_was_rejected(reply).is_some(),
                "{reply:?} is a refusal"
            );
            super::next_paging_command(
                &prompt,
                &[("terminal length 0".to_string(), Ok(reply.to_string()))],
            )
        };
        for (family, refusal) in [
            ("Junos", "         ^\r\nunknown command.\r\n"),
            ("Junos", "syntax error, expecting <command>."),
            ("Comware", "% Unrecognized command found at '^' position."),
            (
                "Huawei",
                "Error: Unrecognized command found at '^' position.",
            ),
            ("Gaia", "CLINFR0329  Invalid command:'terminal length 0'."),
            ("RouterOS", "bad command name terminal (line 1 column 1)"),
            (
                "a wireless controller",
                "Incorrect usage.  Use the '?' or <TAB> key to list commands.",
            ),
            (
                "FortiOS",
                "command parse error before 'length'\nCommand fail. Return code -61",
            ),
            ("FortiOS", "Unknown action 0"),
            (
                "ASA",
                "          ^\nERROR: % Invalid input detected at '^' marker.",
            ),
        ] {
            assert_eq!(after(refusal), None, "{family}: {refusal:?}");
        }
        // PAN-OS has its own, sent once.
        let refusal = "Unknown command: terminal\r\nInvalid syntax.";
        assert_eq!(after(refusal), Some("set cli pager off"));
        for answer in ["", "Invalid syntax."] {
            let both = [
                ("terminal length 0".to_string(), Ok(refusal.to_string())),
                ("set cli pager off".to_string(), Ok(answer.to_string())),
            ];
            assert_eq!(super::next_paging_command(&prompt, &both), None);
        }
        // Refusals that name no such family are still followed by it.
        for refusal in [
            "% Invalid input detected at '^' marker.",
            "% Incomplete command.",
            "Command authorization failed.\r\n% Authorization failed.",
        ] {
            assert_eq!(after(refusal), Some("no page"), "{refusal:?}");
        }
    }

    /// The login a host accepted last time goes ahead of the others, behind
    /// the logins named for that device itself; one that is not among those
    /// offered is not added; the rest keep their order.
    #[test]
    fn the_remembered_login_goes_first_behind_the_devices_own() {
        let order = |kept: usize, last: &str| {
            let mut logins = vec!["own", "site", "run", "spare", "old"];
            let found = super::remembered_login_first(&mut logins, kept, |l| *l == last);
            (found, logins)
        };
        assert_eq!(
            order(0, "spare"),
            (true, vec!["spare", "own", "site", "run", "old"])
        );
        assert_eq!(
            order(1, "spare"),
            (true, vec!["own", "spare", "site", "run", "old"])
        );
        // Already ahead: nothing moves, and it is still the one offered first.
        assert_eq!(
            order(1, "own"),
            (true, vec!["own", "site", "run", "spare", "old"])
        );
        assert_eq!(
            order(1, "site"),
            (true, vec!["own", "site", "run", "spare", "old"])
        );
        // Not one of those offered: the order is the usual one.
        assert_eq!(
            order(0, "deleted"),
            (false, vec!["own", "site", "run", "spare", "old"])
        );
    }

    /// A place is written and read back alike, and one with no port in it
    /// is SSH's own.
    #[test]
    fn a_place_kept_without_a_port_reads_as_port_22() {
        use super::{login_memory_place, read_memory_place};
        for (address, port, kept) in [
            ("192.0.2.10", 22, "192.0.2.10"),
            ("192.0.2.10", 2222, "192.0.2.10:2222"),
            ("Edge.example.test", 2222, "edge.example.test:2222"),
            ("2001:db8::1", 22, "2001:db8::1"),
            ("2001:db8::1", 2222, "[2001:db8::1]:2222"),
        ] {
            assert_eq!(login_memory_place(address, port), kept);
            assert_eq!(
                read_memory_place(kept),
                (address.to_ascii_lowercase(), port),
                "{kept}"
            );
        }
        assert_eq!(login_memory_place(" ", 2222), "");
    }

    /// A host's login is found by the address it is reached on, then by the
    /// name a neighbour gives it, whatever the case; what a host accepts or
    /// refuses is heard with its address and its name and nothing else.
    #[test]
    fn a_hosts_login_is_remembered_by_address_then_by_name() {
        use super::{login_memory_places, Credentials, RememberedLogins, Secret};
        let login = |user: &str| Credentials {
            username: user.into(),
            password: Secret::new("not-a-real-password"),
            enable_password: None,
        };
        let (memory, mut heard) = RememberedLogins::new([
            ("192.0.2.10".to_string(), login("by-address")),
            ("192.0.2.10:2222".to_string(), login("other-box")),
            ("Edge-FW-01".to_string(), login("by-name")),
        ]);
        let user = |address: &str, name: Option<&str>| {
            memory.of(address, &[22], name).map(|c| c.username.clone())
        };
        assert_eq!(user("192.0.2.10", None).as_deref(), Some("by-address"));
        assert_eq!(
            user("192.0.2.10", Some("EDGE-FW-01")).as_deref(),
            Some("by-address"),
            "the address first"
        );
        assert_eq!(
            user("192.0.2.77", Some("EDGE-FW-01")).as_deref(),
            Some("by-name"),
            "the same device on another of its addresses"
        );
        // The box behind another port of the address is another device.
        let on = |port: u16| {
            memory
                .of("192.0.2.10", &[port], None)
                .map(|c| &c.username[..])
        };
        assert_eq!(on(2222), Some("other-box"));
        assert_eq!(on(2223), None);
        assert_eq!(on(23), Some("by-address"), "kept before ports were");
        // SSH, then telnet: each port the job tries, in that order.
        assert_eq!(
            login_memory_places("192.0.2.10", &[2222, 23], Some("Edge-FW-01")),
            [
                "192.0.2.10:2222",
                "192.0.2.10:23",
                "192.0.2.10",
                "edge-fw-01"
            ]
        );
        assert_eq!(
            login_memory_places("192.0.2.10", &[22, 23], None),
            ["192.0.2.10", "192.0.2.10:23"]
        );
        assert_eq!(user("192.0.2.77", Some("")), None);
        assert_eq!(user("192.0.2.77", None), None);

        let (spare, named) = (login("spare"), login("by-name"));
        let mut order = vec![&spare, &named];
        let offer = memory.offer(("192.0.2.77", &[22]), Some("edge-fw-01"), &mut order, 0);
        assert!(offer.remembered_first());
        assert_eq!(order[0].username, "by-name");
        // It took the remembered one; then, another time, the other.
        offer.accepted("EDGE-FW-01", 22, &named);
        offer.accepted("EDGE-FW-01", 22, &spare);
        let mut order = vec![&spare];
        let unknown = memory.offer(("192.0.2.10", &[22]), None, &mut order, 0);
        assert!(
            !unknown.remembered_first(),
            "a login this run does not offer is not offered for having been accepted"
        );
        assert_eq!(order.len(), 1);
        unknown.refused();

        let mut said = Vec::new();
        while let Ok(o) = heard.try_recv() {
            said.push((
                o.address,
                o.name,
                o.accepted.map(|c| c.username),
                o.remembered_refused,
            ));
        }
        let (some, fw) = (|s: &str| Some(s.to_string()), "192.0.2.77".to_string());
        assert_eq!(
            said,
            vec![
                (fw.clone(), some("EDGE-FW-01"), some("by-name"), false),
                (fw, some("EDGE-FW-01"), some("spare"), true),
                // What was remembered was not offered, so nothing says it was refused.
                ("192.0.2.10".to_string(), None, None, false),
            ]
        );
        assert!(!format!("{memory:?}").contains("by-address"));
    }

    /// Nothing listening for SSH is a connection that could not be made,
    /// which is what SSH-then-telnet falls back on. It came back as a fault
    /// of the protocol, and a crawl or a backup that asked for telnet where
    /// SSH is refused never tried it.
    /// A connection reset during the handshake has an SSH server behind
    /// it, and is not a reason to try telnet.
    #[test]
    fn a_reset_during_the_handshake_is_not_a_refused_connection() {
        for kind in [
            std::io::ErrorKind::ConnectionReset,
            std::io::ErrorKind::UnexpectedEof,
            std::io::ErrorKind::BrokenPipe,
        ] {
            let e = super::not_connected(
                "192.0.2.1",
                22,
                russh::Error::IO(std::io::Error::from(kind)),
            );
            assert!(matches!(e, SshError::Protocol { .. }), "{kind:?}: {e}");
        }
        let e = super::not_connected(
            "192.0.2.1",
            22,
            russh::Error::IO(std::io::Error::from(std::io::ErrorKind::ConnectionRefused)),
        );
        assert!(matches!(e, SshError::Connect { .. }));
    }

    #[tokio::test]
    async fn a_refused_connection_is_said_as_one() {
        // Bound and never listening: the port stays this test's while it
        // runs, so no other test's server can take it, and a connection to
        // it is refused.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = held.local_addr().unwrap().port();
        let login = Credentials {
            username: "fake-user".into(),
            password: Secret::new("not-a-real-password"),
            enable_password: None,
        };
        let options = SshOptions {
            port,
            connect_timeout: std::time::Duration::from_secs(3),
            ..SshOptions::default()
        };
        let store =
            std::sync::Arc::new(std::sync::Mutex::new(crate::hostkeys::HostKeyStore::new()));
        let device = Device::connect(
            "127.0.0.1",
            &login,
            options.clone(),
            std::sync::Arc::clone(&store),
            None,
        )
        .await;
        assert!(
            matches!(device, Err(SshError::Connect { .. })),
            "{:?}",
            device.err()
        );
        let shell =
            open_shell_first_accepted("127.0.0.1", &[login], options, store, 80, 24, None).await;
        assert!(
            matches!(shell, Err(SshError::Connect { .. })),
            "{:?}",
            shell.err()
        );
    }

    use super::sane_size;

    #[test]
    fn a_terminal_that_has_not_been_laid_out_yet_still_gets_a_usable_pty() {
        // A hidden or unmeasured terminal reports zero columns. A zero-width
        // PTY makes some devices wrap every line at column one.
        assert_eq!(sane_size(0, 0), (20, 5));
    }

    #[test]
    fn an_absurd_size_is_brought_back_to_something_a_device_will_accept() {
        assert_eq!(sane_size(100_000, 100_000), (500, 200));
    }

    #[test]
    fn an_ordinary_window_is_passed_through_untouched() {
        assert_eq!(sane_size(120, 30), (120, 30));
    }

    use super::*;

    /// A channel that carries a message every `every` and never any data:
    /// window adjustments, as a device sends them after our own writes.
    struct NoData {
        every: Duration,
    }

    impl Messages for NoData {
        async fn next_message(&mut self) -> Option<ChannelMsg> {
            tokio::time::sleep(self.every).await;
            Some(ChannelMsg::WindowAdjusted {
                new_size: 2_097_152,
            })
        }
    }

    /// Messages that carry no data do not start the wait again: with one
    /// every 100 ms and no data, a wait of 500 ms is quiet after 500 ms.
    #[tokio::test(start_paused = true)]
    async fn messages_without_data_do_not_stretch_the_wait() {
        let started = tokio::time::Instant::now();
        let got = timeout(
            Duration::from_secs(60),
            next_data(
                Duration::from_millis(500),
                &mut NoData {
                    every: Duration::from_millis(100),
                },
            ),
        )
        .await
        .expect("the wait never ended");
        assert_eq!(got, Received::Quiet);
        let took = started.elapsed();
        assert!(
            took >= Duration::from_millis(500) && took < Duration::from_millis(600),
            "{took:?}"
        );
    }

    /// A password is asked for by a line still being written that ends in a
    /// colon; a line that only mentions one, or is finished, asks nothing.
    #[test]
    fn only_a_line_that_asks_is_a_password_prompt() {
        for asks in [
            "Password: ",
            "enable\r\nPassword:",
            "Enter enable password: ",
            "\u{1b}[2KPassword: ",
        ] {
            assert!(waits_for_password(asks), "{asks:?}");
        }
        for said in [
            "% No password set\r\n",
            "% No password set\r\nSW1>",
            "Invalid password\r\n",
            "Password: \r\n% Access denied\r\nSW1>",
            "enable\r\n",
            "",
        ] {
            assert!(!waits_for_password(said), "{said:?}");
        }
    }

    #[test]
    fn legacy_algorithms_are_offered_but_never_preferred() {
        // The order is the whole point: a modern device must still negotiate
        // modern algorithms, and the SHA-1 names exist only so an old switch
        // is reachable at all.
        let p = network_device_algorithms();

        let kex: Vec<&str> = p.kex.iter().map(|k| k.as_ref()).collect();
        assert!(
            kex.contains(&"diffie-hellman-group14-sha1"),
            "no legacy kex: {kex:?}"
        );
        assert!(kex.contains(&"diffie-hellman-group-exchange-sha1"));
        let modern = kex.iter().position(|k| *k == "curve25519-sha256").unwrap();
        let legacy = kex
            .iter()
            .position(|k| *k == "diffie-hellman-group14-sha1")
            .unwrap();
        assert!(modern < legacy, "SHA-1 kex must sit below the modern ones");

        let macs: Vec<&str> = p.mac.iter().map(|m| m.as_ref()).collect();
        assert!(macs.contains(&"hmac-sha1"));
        let modern = macs
            .iter()
            .position(|m| *m == "hmac-sha2-256-etm@openssh.com")
            .unwrap();
        let legacy = macs.iter().position(|m| *m == "hmac-sha1").unwrap();
        assert!(modern < legacy, "SHA-1 MACs must sit below the modern ones");

        let ciphers: Vec<&str> = p.cipher.iter().map(|c| c.as_ref()).collect();
        assert!(
            ciphers.contains(&"aes256-cbc"),
            "CBC is common on older IOS"
        );
        let modern = ciphers.iter().position(|c| *c == "aes256-ctr").unwrap();
        let legacy = ciphers.iter().position(|c| *c == "aes256-cbc").unwrap();
        assert!(modern < legacy, "CBC must sit below CTR and GCM");
    }

    /// An old switch answered `theirs: ["diffie-hellman-group1-sha1"]`
    /// and nothing else. russh implements it; it has to be offered — last,
    /// because it is a 1024-bit group, so anything better still wins. The
    /// same generation sometimes wants `3des-cbc` next, which is offered
    /// last among the ciphers.
    #[test]
    fn a_switch_that_only_speaks_group1_finds_a_match_and_nothing_better_moves() {
        let p = network_device_algorithms();
        let kex: Vec<&str> = p.kex.iter().map(|k| k.as_ref()).collect();
        assert!(kex.contains(&"diffie-hellman-group1-sha1"), "{kex:?}");
        assert_eq!(
            kex.iter()
                .rfind(|k| !k.starts_with("ext-info") && !k.starts_with("kex-strict")),
            Some(&"diffie-hellman-group1-sha1"),
            "group1 must be the very last kex: {kex:?}"
        );
        assert_eq!(
            kex.first(),
            Some(&Preferred::DEFAULT.kex[0].as_ref()),
            "the first choice is still russh's"
        );
    }

    /// The lab 9300 tears the session down on a refused password
    /// attempt, so the method choice must come from what the server
    /// advertises — and a server advertising nothing gets
    /// keyboard-interactive, never the fatal password try.
    #[test]
    fn password_only_when_the_server_takes_passwords() {
        use russh::{MethodKind, MethodSet};
        let none: MethodSet = MethodSet::empty();
        assert!(
            !password_first(&none),
            "an empty advertisement must not invite a password"
        );
        let ki_only = MethodSet::from(&[MethodKind::KeyboardInteractive][..]);
        assert!(!password_first(&ki_only));
        let both = MethodSet::from(&[MethodKind::Password, MethodKind::KeyboardInteractive][..]);
        assert!(password_first(&both));
    }

    /// NIST ECDH is offered to every device, and nothing SHA-1 or CBC is
    /// offered without the older algorithms.
    #[test]
    fn every_session_offers_nist_ecdh_and_no_sha1() {
        let p = modern_device_algorithms();
        let kex: Vec<&str> = p.kex.iter().map(|k| k.as_ref()).collect();
        for want in [
            "ecdh-sha2-nistp521",
            "ecdh-sha2-nistp384",
            "ecdh-sha2-nistp256",
        ] {
            assert!(kex.contains(&want), "no {want}: {kex:?}");
        }
        assert_eq!(
            kex.first(),
            Some(&Preferred::DEFAULT.kex[0].as_ref()),
            "the first choice is still russh's"
        );
        assert!(!kex.iter().any(|k| k.contains("sha1")), "{kex:?}");
        assert_eq!(p.cipher, Preferred::DEFAULT.cipher);
        assert_eq!(p.mac, Preferred::DEFAULT.mac);
    }

    /// The lab 9300 is locked to `ip ssh server algorithm kex
    /// ecdh-sha2-nistp521 ecdh-sha2-nistp384` and refused every client offer
    /// — "No common Kex algorithm". IOS-XE hardening guides recommend
    /// exactly that pair, so this is what a locked-down enterprise switch
    /// looks like, not an oddity.
    #[test]
    fn nist_ecdh_kex_is_offered_for_hardened_ios_xe() {
        let p = network_device_algorithms();
        let kex: Vec<&str> = p.kex.iter().map(|k| k.as_ref()).collect();
        for want in [
            "ecdh-sha2-nistp521",
            "ecdh-sha2-nistp384",
            "ecdh-sha2-nistp256",
        ] {
            assert!(kex.contains(&want), "{want} missing: {kex:?}");
        }
        // Preference order: modern curves first, NIST ECDH next, SHA-1 last.
        let curve = kex.iter().position(|k| *k == "curve25519-sha256").unwrap();
        let nist = kex.iter().position(|k| *k == "ecdh-sha2-nistp521").unwrap();
        let sha1 = kex
            .iter()
            .position(|k| *k == "diffie-hellman-group14-sha1")
            .unwrap();
        assert!(curve < nist && nist < sha1, "order wrong: {kex:?}");
    }

    /// A device with no curve25519 that offers a group exchange beside
    /// NIST ECDH or a fixed group it computes quickly uses one of those:
    /// the group exchange, and the largest fixed groups, come after them.
    /// Nothing russh's own list holds is dropped, its markers included,
    /// and no name is offered twice.
    #[test]
    fn a_group_exchange_comes_after_ecdh_and_the_quick_fixed_groups() {
        let p = modern_device_algorithms();
        let kex: Vec<&str> = p.kex.iter().map(|k| k.as_ref()).collect();
        let at = |name: &str| {
            kex.iter()
                .position(|k| *k == name)
                .unwrap_or_else(|| panic!("no {name}: {kex:?}"))
        };
        let group_exchange = at("diffie-hellman-group-exchange-sha256");
        for sooner in [
            "mlkem768x25519-sha256",
            "curve25519-sha256",
            "curve25519-sha256@libssh.org",
            "ecdh-sha2-nistp256",
            "ecdh-sha2-nistp384",
            "ecdh-sha2-nistp521",
            "diffie-hellman-group16-sha512",
            "diffie-hellman-group14-sha256",
        ] {
            assert!(
                at(sooner) < group_exchange,
                "{sooner} is after the group exchange: {kex:?}"
            );
        }
        for later in [
            "diffie-hellman-group15-sha512",
            "diffie-hellman-group17-sha512",
            "diffie-hellman-group18-sha512",
        ] {
            assert!(
                group_exchange < at(later),
                "{later} is before the group exchange: {kex:?}"
            );
        }
        for name in Preferred::DEFAULT.kex.iter() {
            assert!(p.kex.contains(name), "{} was dropped", name.as_ref());
        }
        for marker in ["ext-info-c", "kex-strict-c-v00@openssh.com"] {
            assert!(kex.contains(&marker), "no {marker}: {kex:?}");
        }
        let mut seen = std::collections::HashSet::new();
        assert!(kex.iter().all(|k| seen.insert(*k)), "a name twice: {kex:?}");

        // The older algorithms follow all of it, in the order they had.
        let older = network_device_algorithms();
        assert_eq!(older.kex[..p.kex.len()], p.kex[..]);
    }

    /// A group exchange asks for a group of 2048 to 8192 bits and prefers
    /// 4096, on every connection this module makes: russh's own 3072 to
    /// 8192, preferring 8192, refused a device whose largest group is 2048
    /// bits.
    #[test]
    fn a_group_exchange_asks_for_2048_to_8192_bits_and_prefers_4096() {
        assert_eq!(GROUP_EXCHANGE_BITS, (2048, 4096, 8192));
        let sizes = group_exchange_sizes();
        assert_eq!(
            (
                sizes.min_group_size(),
                sizes.preferred_group_size(),
                sizes.max_group_size()
            ),
            GROUP_EXCHANGE_BITS
        );
        for config in [
            session_config(modern_device_algorithms(), None, None),
            session_config(
                network_device_algorithms(),
                Some(Duration::from_secs(300)),
                Some(Keepalive::ENGINE),
            ),
        ] {
            assert_eq!(
                (
                    config.gex.min_group_size(),
                    config.gex.preferred_group_size(),
                    config.gex.max_group_size()
                ),
                GROUP_EXCHANGE_BITS
            );
        }
    }

    /// The one connection made again after a key exchange that did not
    /// complete offers no group exchange, and everything else exactly as
    /// before, in the same order.
    #[test]
    fn the_connection_made_again_offers_no_group_exchange_and_all_the_rest() {
        let all = network_device_algorithms();
        let again = without_group_exchange(all.clone());
        let names: Vec<&str> = again.kex.iter().map(|k| k.as_ref()).collect();
        assert!(
            !names.iter().any(|k| k.contains("group-exchange")),
            "{names:?}"
        );
        let expected: Vec<&str> = all
            .kex
            .iter()
            .map(|k| k.as_ref())
            .filter(|k| !k.contains("group-exchange"))
            .collect();
        assert_eq!(names, expected);
        assert_eq!(names.len() + 2, all.kex.len());
        for fixed in ["diffie-hellman-group14-sha1", "diffie-hellman-group1-sha1"] {
            assert!(names.contains(&fixed), "no {fixed}: {names:?}");
        }
        assert_eq!(again.key, all.key);
        assert_eq!(again.cipher, all.cipher);
        assert_eq!(again.mac, all.mac);
    }

    /// A key exchange that started and did not complete is said as that,
    /// with the sizes a group may have, and is not taken for a device that
    /// offers no algorithm in common.
    #[test]
    fn a_key_exchange_that_did_not_complete_is_said_as_that() {
        let once = SshError::KeyExchange {
            host: "192.0.2.7".into(),
            again: false,
        };
        assert!(once.key_exchange_refused());
        assert!(!once.no_common_algorithm());
        assert_eq!(once.device_offers(), None);
        let said = once.to_string();
        assert!(said.starts_with("192.0.2.7 answered SSH"), "{said}");
        assert!(said.contains("key exchange did not complete"), "{said}");
        assert!(said.contains("between 2048 and 8192 bits"), "{said}");
        assert!(!said.contains("once more"), "{said}");

        let twice = SshError::KeyExchange {
            host: "192.0.2.7".into(),
            again: true,
        };
        assert!(twice.key_exchange_refused());
        let said = twice.to_string();
        assert!(
            said.ends_with(
                "connecting once more without group exchange did not open a session either"
            ),
            "{said}"
        );

        let other = SshError::Protocol {
            host: "192.0.2.7".into(),
            source: russh::Error::KexInit,
        };
        assert!(!other.key_exchange_refused());
    }

    /// A DSA host key and `3des-cbc` are offered where the older
    /// algorithms are, each the last of its kind, and to no other session.
    #[test]
    fn a_dsa_host_key_and_3des_are_offered_last_and_only_as_older_algorithms() {
        let older = network_device_algorithms();
        let keys: Vec<String> = older.key.iter().map(|k| k.to_string()).collect();
        assert_eq!(keys.last().map(String::as_str), Some("ssh-dss"), "{keys:?}");
        assert_eq!(
            older.key[..older.key.len() - 1],
            Preferred::DEFAULT.key[..],
            "the host keys before it are russh's, in its order"
        );
        let ciphers: Vec<&str> = older.cipher.iter().map(|c| c.as_ref()).collect();
        assert_eq!(ciphers.last(), Some(&"3des-cbc"), "{ciphers:?}");
        assert!(
            ciphers.iter().position(|c| *c == "aes128-cbc").unwrap() < ciphers.len() - 1,
            "AES in CBC mode is chosen before it: {ciphers:?}"
        );

        let modern = modern_device_algorithms();
        assert_eq!(modern.key, Preferred::DEFAULT.key);
        assert!(!modern.key.contains(&russh::keys::Algorithm::Dsa));
        assert!(!modern.cipher.iter().any(|c| c.as_ref() == "3des-cbc"));
    }

    /// A session on a DSA host key or on `3des-cbc` is on older
    /// algorithms, as one on a SHA-1 key exchange or MAC is; one on the
    /// newer names throughout is not.
    #[test]
    fn a_session_on_a_dsa_host_key_or_3des_is_on_older_algorithms() {
        use russh::keys::Algorithm;
        let newer_macs = [mac::HMAC_SHA256, mac::HMAC_SHA256];
        assert!(!offered_only_as_older(
            &kex::CURVE25519,
            &Algorithm::Ed25519,
            &cipher::AES_256_CTR,
            &newer_macs,
        ));
        assert!(!offered_only_as_older(
            &kex::ECDH_SHA2_NISTP384,
            &Algorithm::Rsa {
                hash: Some(HashAlg::Sha256)
            },
            &cipher::AES_256_GCM,
            &[mac::NONE, mac::NONE],
        ));
        assert!(offered_only_as_older(
            &kex::CURVE25519,
            &Algorithm::Dsa,
            &cipher::AES_256_CTR,
            &newer_macs,
        ));
        assert!(offered_only_as_older(
            &kex::CURVE25519,
            &Algorithm::Ed25519,
            &cipher::TRIPLE_DES_CBC,
            &newer_macs,
        ));
        assert!(offered_only_as_older(
            &kex::DH_G14_SHA1,
            &Algorithm::Ed25519,
            &cipher::AES_256_CTR,
            &newer_macs,
        ));
        assert!(offered_only_as_older(
            &kex::CURVE25519,
            &Algorithm::Ed25519,
            &cipher::AES_256_CTR,
            &[mac::HMAC_SHA256, mac::HMAC_SHA1],
        ));
    }

    /// Asks that go unanswered do not end an engine's session during a
    /// command that prints nothing for two minutes, the longest any
    /// command is allowed, nor before the connection's own limit on
    /// silence: a device that answers no keepalive kept its session only
    /// for a minute.
    #[test]
    fn unanswered_keepalives_outlast_a_long_silent_command() {
        let engine = Keepalive::ENGINE;
        assert!(
            engine.silence_allowed() >= Duration::from_secs(120) * 2,
            "{:?}",
            engine.silence_allowed()
        );
        assert!(
            engine.silence_allowed() >= ENGINE_QUIET_LIMIT,
            "unanswered asks end the session after {:?}, before the {:?} of silence the connection allows",
            engine.silence_allowed(),
            ENGINE_QUIET_LIMIT
        );
        // A firewall between still sees traffic well inside a minute.
        assert!(engine.interval <= Duration::from_secs(30));
        // The count is what the connection is given, and an interval
        // alone changes nothing else.
        let config = session_config(
            modern_device_algorithms(),
            Some(ENGINE_QUIET_LIMIT),
            Some(engine),
        );
        assert_eq!(config.keepalive_interval, Some(engine.interval));
        assert_eq!(config.keepalive_max, engine.max_unanswered);
        assert_eq!(config.inactivity_timeout, Some(ENGINE_QUIET_LIMIT));
        let quick = Keepalive {
            interval: Duration::from_millis(250),
            ..engine
        };
        assert_eq!(quick.silence_allowed(), Duration::from_millis(250) * 11);
        // A session with no keepalive asks nothing and is never ended
        // for an ask.
        let none = session_config(modern_device_algorithms(), None, None);
        assert_eq!(none.keepalive_interval, None);
        assert_eq!(none.keepalive_max, 0);
        assert_eq!(none.inactivity_timeout, None);
    }

    fn asked(prompt: &str, echo: bool) -> client::Prompt {
        client::Prompt {
            prompt: prompt.to_string(),
            echo,
        }
    }

    /// A server that takes only keyboard-interactive and asks for the
    /// password in other words is given it: one prompt, hidden, in the
    /// first round, naming no second factor.
    #[test]
    fn one_hidden_prompt_in_the_first_round_is_given_the_password() {
        for prompt in [
            "Response: ",
            "Mot de passe : ",
            "Kennwort:",
            "login secret>",
            "",
        ] {
            assert_eq!(
                answers_to("", "", &[asked(prompt, false)], true, &[]),
                vec![Answer::Password],
                "{prompt:?}"
            );
        }
        // Worded as a password, it is given whatever the round.
        assert_eq!(
            answers_to("", "", &[asked("Password: ", false)], false, &[]),
            vec![Answer::Password]
        );
        // The method's own name, given as the round's, names no key.
        assert_eq!(
            answers_to(
                "Keyboard-interactive authentication",
                "",
                &[asked("Response: ", false)],
                true,
                &[]
            ),
            vec![Answer::Password]
        );
    }

    /// The password is not guessed at in a later round, nor once it has
    /// been sent, nor to a prompt that shows what is typed, nor to one of
    /// several, nor to anything that names a second factor or asks for a
    /// yes or a no.
    #[test]
    fn the_password_is_not_given_to_a_prompt_that_may_not_be_asking_for_it() {
        let nothing = vec![Answer::Nothing];
        // A later round, or the password already sent by the password
        // method: `unworded` is false.
        assert_eq!(
            answers_to("", "", &[asked("Response: ", false)], false, &[]),
            nothing
        );
        // What is typed is shown: not a secret.
        assert_eq!(
            answers_to("", "", &[asked("Response: ", true)], true, &[]),
            nothing
        );
        // Two fields.
        assert_eq!(
            answers_to(
                "",
                "",
                &[asked("Response: ", false), asked("Again: ", false)],
                true,
                &[]
            ),
            vec![Answer::Nothing, Answer::Nothing]
        );
        // No prompt at all: the server talking.
        assert_eq!(answers_to("", "", &[], true, &[]), Vec::<Answer>::new());
        // A second factor, named in the prompt, the round's name or its
        // instructions.
        for prompt in [
            "Passcode or option (1-1): ",
            "Enter your token: ",
            "OTP: ",
            "Verification code: ",
            "Duo: ",
            "Enter PIN: ",
            "One-time secret: ",
            "Approve the push, then press Enter: ",
            // Named only by the product that gives it, or by a word a
            // product's name holds.
            "YubiKey for `netops': ",
            "FortiToken: ",
            "Enter passphrase: ",
            "Security key: ",
            "TAN: ",
            "Authy: ",
            "VIP Access: ",
            "RSA tokencode: ",
            "TOTP: ",
        ] {
            assert_eq!(
                answers_to("", "", &[asked(prompt, false)], true, &[]),
                nothing,
                "{prompt:?}"
            );
        }
        assert_eq!(
            answers_to("Duo", "", &[asked("Response: ", false)], true, &[]),
            nothing
        );
        assert_eq!(
            answers_to(
                "",
                "Duo two-factor login for admin",
                &[asked("Response: ", false)],
                true,
                &[]
            ),
            nothing
        );
        // A notice to accept, with no answer known for it.
        for prompt in [
            "Do you accept? ",
            "Accept the terms (yes/no): ",
            "Press Enter to continue",
        ] {
            assert_eq!(
                answers_to("", "", &[asked(prompt, false)], true, &[]),
                nothing,
                "{prompt:?}"
            );
        }
    }

    /// A notice put as a question at the login is answered with what the
    /// handshake carries for it and never with the password; with nothing
    /// carried it is answered with nothing, as before.
    #[test]
    fn a_notice_at_the_login_gets_its_own_answer_and_never_the_password() {
        let banner = BannerAnswer {
            prompt: "Do you accept".into(),
            answer: "yes".into(),
        };
        let carried = std::slice::from_ref(&banner);
        let question = "Do you accept and acknowledge the statement above ? (yes/no) : ";
        assert_eq!(
            answers_to("", "", &[asked(question, true)], true, carried),
            vec![Answer::Banner]
        );
        // Hidden, alone and first: still its own answer.
        assert_eq!(
            answers_to("", "", &[asked(question, false)], true, carried),
            vec![Answer::Banner]
        );
        // Whatever the case of its letters, and beside the password.
        assert_eq!(
            answers_to(
                "",
                "",
                &[asked("Password: ", false), asked("DO YOU ACCEPT? ", true)],
                false,
                carried
            ),
            vec![Answer::Password, Answer::Banner]
        );
        // A notice that mentions passwords is the notice.
        assert_eq!(
            answers_to(
                "",
                "",
                &[asked("Passwords are recorded. Do you accept? ", false)],
                true,
                carried
            ),
            vec![Answer::Banner]
        );
        // Another question is not the notice.
        assert_eq!(
            answers_to("", "", &[asked("Password: ", false)], true, carried),
            vec![Answer::Password]
        );
        // Nothing carried: nothing answered, and no password.
        assert_eq!(
            answers_to("", "", &[asked(question, true)], true, &[]),
            vec![Answer::Nothing]
        );
        assert_eq!(
            answers_to("", "", &[asked(question, false)], true, &[]),
            vec![Answer::Nothing]
        );
        // An empty text matches no prompt.
        let empty = [BannerAnswer {
            prompt: "  ".into(),
            answer: "yes".into(),
        }];
        assert_eq!(
            answers_to("", "", &[asked("Token: ", true)], true, &empty),
            vec![Answer::Nothing]
        );
    }

    /// A session that does not yet know what the device is carries the
    /// notice of every kind of device that has one: a question is the
    /// notice whose text it holds and is given that one's answer, and a
    /// question that holds none of them is as it was with none carried.
    #[test]
    fn a_notice_among_several_carried_gets_the_answer_of_the_one_it_holds() {
        let known = [
            BannerAnswer {
                prompt: "(Press 'a' to accept):".into(),
                answer: "a".into(),
            },
            BannerAnswer {
                prompt: "Do you accept".into(),
                answer: "yes".into(),
            },
        ];
        let question = "Do you accept and acknowledge the statement above ? (yes/no) : ";
        assert_eq!(
            answers_to("", "", &[asked(question, true)], true, &known),
            vec![Answer::Banner]
        );
        let answer = |prompt: &str| notice_held(prompt, &known).map(|b| b.answer.as_str());
        assert_eq!(answer(question), Some("yes"));
        assert_eq!(
            answer("Use of this system is recorded. (PRESS 'A' TO ACCEPT): "),
            Some("a")
        );
        assert_eq!(answer("Password: "), None);
        assert_eq!(answer("Accept the terms (yes/no): "), None);
        assert_eq!(
            answers_to("", "", &[asked("Password: ", false)], true, &known),
            vec![Answer::Password]
        );
        assert_eq!(
            answers_to(
                "",
                "",
                &[asked("Accept the terms (yes/no): ", false)],
                true,
                &known
            ),
            vec![Answer::Nothing]
        );
        assert_eq!(notice_held(question, &[]), None);
    }

    #[test]
    fn a_password_never_appears_in_debug_output() {
        // Credentials end up in an error message or a log line eventually, and
        // this is what makes that impossible rather than merely unlikely.
        let creds = Credentials {
            username: "admin".into(),
            password: Secret::new("hunter2"),
            enable_password: Some(Secret::new("enable-secret")),
        };
        let rendered = format!("{creds:?}");
        assert!(!rendered.contains("hunter2"), "password leaked: {rendered}");
        assert!(
            !rendered.contains("enable-secret"),
            "enable password leaked: {rendered}"
        );
        assert!(
            rendered.contains("admin"),
            "the username is not secret and is useful"
        );
    }

    /// The answer given to a session held at a pager or a notice is logged
    /// as the keys a person would name, not as a list of byte values.
    #[test]
    fn the_keys_sent_to_a_held_session_are_logged_in_words() {
        assert_eq!(keys_in_words(b"y\n"), "`y` and Enter");
        assert_eq!(keys_in_words(b"a\n"), "`a` and Enter");
        assert_eq!(keys_in_words(b" "), "a space");
        assert_eq!(keys_in_words(b"\r"), "Enter");
        assert_eq!(keys_in_words(b"\r\n"), "Enter");
        assert_eq!(keys_in_words(&[0x03]), "byte 3");
        assert_eq!(keys_in_words(b""), "nothing");
    }

    /// A password the server refused is not offered to it again under
    /// keyboard-interactive: that follows only a password that was taken
    /// with more wanted, or a server that no longer lists the password
    /// method.
    #[test]
    fn a_refused_password_is_not_given_again_as_keyboard_interactive() {
        use russh::{MethodKind, MethodSet};
        let both = MethodSet::from(&[MethodKind::Password, MethodKind::KeyboardInteractive][..]);
        let keyboard = MethodSet::from(&[MethodKind::KeyboardInteractive][..]);
        let password = MethodSet::from(&[MethodKind::Password][..]);
        assert!(!keyboard_interactive_follows(&both, false));
        assert!(keyboard_interactive_follows(&both, true));
        assert!(keyboard_interactive_follows(&keyboard, false));
        assert!(!keyboard_interactive_follows(&password, false));
        assert!(!keyboard_interactive_follows(&password, true));
    }

    /// A name that cannot be found is told apart from a device that does
    /// not answer, on Windows by the resolver's error number and elsewhere
    /// by the standard library's message.
    #[test]
    fn a_name_with_no_address_is_told_apart_on_every_system() {
        use std::io::Error;
        let unix = Error::other("failed to lookup address information: Name or service not known");
        assert!(super::lookup_failed(&unix, false) && super::lookup_failed(&unix, true));
        for code in [11001, 11002, 11003, 11004] {
            let windows = Error::from_raw_os_error(code);
            assert!(super::lookup_failed(&windows, true), "{code}");
            // The same number means something else where it is not Winsock's.
            assert!(!super::lookup_failed(&windows, false), "{code}");
        }
        let refused = Error::from(std::io::ErrorKind::ConnectionRefused);
        assert!(!super::lookup_failed(&refused, true) && !super::lookup_failed(&refused, false));

        let through_ssh = SshError::Protocol {
            host: "nowhere.example".into(),
            source: russh::Error::IO(Error::other(
                "failed to lookup address information: Name or service not known",
            )),
        };
        assert!(through_ssh.name_not_found());
        let through_telnet = SshError::Connect {
            host: "nowhere.example".into(),
            port: 23,
            source: Error::other("failed to lookup address information: Name or service not known"),
        };
        assert!(through_telnet.name_not_found());
        let reset = SshError::Protocol {
            host: "192.0.2.7".into(),
            source: russh::Error::IO(Error::from(std::io::ErrorKind::ConnectionReset)),
        };
        assert!(!reset.name_not_found());
    }

    /// What a device offers where nothing was agreed is named from the
    /// failed key exchange, without the markers a newer server adds.
    #[test]
    fn a_failed_key_exchange_names_what_the_device_offers() {
        let e = SshError::Protocol {
            host: "192.0.2.7".into(),
            source: russh::Error::NoCommonAlgo {
                kind: russh::AlgorithmKind::Kex,
                ours: vec!["curve25519-sha256".into()],
                theirs: vec![
                    "diffie-hellman-group-exchange-sha1".into(),
                    "diffie-hellman-group14-sha1".into(),
                    "kex-strict-s-v00@openssh.com".into(),
                ],
            },
        };
        assert!(e.no_common_algorithm());
        assert_eq!(
            e.device_offers(),
            Some((
                "key exchange",
                vec![
                    "diffie-hellman-group-exchange-sha1".to_string(),
                    "diffie-hellman-group14-sha1".to_string()
                ]
            ))
        );
        let other = SshError::AuthFailed {
            host: "192.0.2.7".into(),
        };
        assert_eq!(other.device_offers(), None);
    }

    #[test]
    fn the_password_challenge_is_told_apart_from_the_second_factor() {
        // Answering a Duo passcode prompt with the account password would send
        // the password to Duo and fail in a confusing way.
        assert!(looks_like_password("Password: "));
        assert!(looks_like_password("admin@10.1.1.1's password:"));
        assert!(!looks_like_password("Passcode or option (1-1): "));
        assert!(!looks_like_password("Duo two-factor login for admin"));
        assert!(!looks_like_password(
            "Enter a passcode or select one of the following options:"
        ));
    }

    #[test]
    fn the_waiting_message_prefers_what_the_device_said() {
        // The device names the service; anything invented here would not.
        let m = second_factor_message("Duo two-factor login for admin");
        assert!(m.contains("Duo two-factor login for admin"));
        assert!(m.contains("phone"), "it must tell the user where to look");

        let m = second_factor_message("   ");
        assert!(m.contains("phone"));
        assert!(
            !m.starts_with("—"),
            "an empty instruction should not leave a dangling dash"
        );
    }

    #[test]
    fn the_auth_deadline_is_far_longer_than_the_connect_deadline() {
        // A person has to reach for a phone. Sharing one timeout would either
        // make unreachable devices slow to fail or make Duo impossible.
        let o = SshOptions::default();
        assert!(
            o.auth_timeout >= o.connect_timeout * 5,
            "auth {:?} should dwarf connect {:?}",
            o.auth_timeout,
            o.connect_timeout
        );
        assert!(
            o.connect_timeout <= Duration::from_secs(10),
            "a dead device must fail fast"
        );
        assert!(
            o.auth_timeout >= Duration::from_secs(60),
            "a push needs time to be approved"
        );
    }

    #[test]
    fn errors_say_which_device_and_what_to_do() {
        // These are read by someone deciding whether the device, the network or
        // the credentials are at fault.
        let e = SshError::AuthTimeout {
            host: "10.1.1.1".into(),
            timeout: Duration::from_secs(90),
        };
        let msg = e.to_string();
        assert!(msg.contains("10.1.1.1"));
        assert!(
            msg.contains("Duo"),
            "the likely cause should be named: {msg}"
        );

        let e = SshError::ConnectTimeout {
            host: "10.1.1.2".into(),
            timeout: Duration::from_secs(8),
        };
        assert!(e.to_string().contains("10.1.1.2"));
    }
}
