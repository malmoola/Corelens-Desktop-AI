//! Reaching a device through another device's own SSH.
//!
//! A crawl that hops: log in to a device, then from
//! that device's own prompt run `ssh` to the next one, and on down the
//! chain, instead of opening a new SSH session to every address straight
//! from the machine Corelens runs on. That is how an engineer reaches a
//! switch that only the core can see, and it is what a jump host is for.
//!
//! This module is the part with no I/O: a small state machine that, given
//! what has come back on the channel so far, says what to send next — the
//! answer to the host-key question, the password at the right moment — and
//! when the login has landed or failed. The byte-pushing lives in
//! `Device::hop_to`, which drives it over the channel it already owns.
//!
//! **It never writes to the device it passes through.** The `ssh` command
//! is sent with `UserKnownHostsFile=/dev/null`, so the intermediate switch
//! keeps no record of where Corelens went, and with the fingerprint question
//! left on. The fingerprint the client shows is compared with the one
//! Corelens remembers for that device from there before the question is
//! answered, and the password is typed at the next device's own prompt,
//! never before it.
//!
//! Every device that advertises CDP or LLDP is a possible intermediate, so
//! the command is spelled the way the device running it spells `ssh`
//! ([`HopDialect`], picked from the platform the crawl already identified):
//! OpenSSH's `ssh user@host` on a Linux-shell switch (Cumulus, SONiC) or a
//! host — an SN2010, for one — the bare `ssh user@host` an EOS, Junos,
//! AOS-CX, Dell or Comware CLI takes, Cisco's `ssh -l user host` on IOS,
//! NX-OS and IOS-XR, and FortiOS's `execute ssh user@host`. The handshake
//! after the command — the fingerprint question, the password, the landing
//! — is the same whatever the pair, so only the command and the way out
//! differ. A platform with no known client form (an ArubaOS-Switch menu,
//! an AireOS controller) is not a hop origin, and the crawl reaches past it
//! directly and says so rather than guess a command.

/// How a device spells "open an SSH session to another device". Picked from
/// the platform the crawl identified (see `dialect::hop_dialect_for`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HopDialect {
    /// `ssh <options> user@host` — OpenSSH, on a Linux shell or a host.
    /// The options keep the hop off the intermediate's `known_hosts`.
    #[default]
    OpenSsh,
    /// `ssh user@host` — a network CLI that takes the OpenSSH user@host form
    /// without the `-o` options (Arista EOS, Junos, ArubaOS-CX, Dell OS10,
    /// Comware, Huawei). The default for an unrecognised CLI, too.
    UserAtHost,
    /// `ssh -l user host` — Cisco IOS, IOS-XE, NX-OS, IOS-XR.
    CiscoDashL,
    /// `execute ssh user@host` — FortiOS.
    FortiOs,
}

/// Whose ssh client a hop is typed on, where the way it takes another port
/// than 22 is in the maker's own command reference. Read there and not
/// against hardware:
///
/// - IOS and IOS XE: `ssh -l user-id -p port-num {ip-addr | hostname}`
///   (Cisco IOS Security Command Reference, Commands S to Z).
/// - IOS XR: `ssh {address | hostname} port port-num username user-id`, the
///   port 1025 to 65535 (System Security Command Reference).
/// - EOS: `ssh -l login -p <1 to 65535> SERVER`, the server last (EOS User
///   Manual, Session Management Commands).
/// - Junos: `ssh host <port port-number>`, the user in the host (Junos OS
///   CLI reference, ssh).
/// - FortiOS, which [`HopDialect::FortiOs`] already says: `execute ssh
///   <user@host> [port]` (FortiOS CLI Reference).
///
/// NX-OS documents `ssh [username@]{address | hostname} [vrf name]` and no
/// port, so it is not here, and neither is any client nobody has read of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SshClient {
    Ios,
    IosXr,
    Eos,
    Junos,
    #[default]
    Unread,
}

impl SshClient {
    /// Every client.
    pub const ALL: [SshClient; 5] = [
        SshClient::Ios,
        SshClient::IosXr,
        SshClient::Eos,
        SshClient::Junos,
        SshClient::Unread,
    ];
}

/// Whether `user` and `address` may be typed into another device's command
/// line. `Err` says which is not, in words for a person.
///
/// The command a hop types is run by the device passed through, and what a
/// project holds as a device's address is whatever somebody typed or
/// imported. An address that goes on after the address (`; touch x`, a line
/// break and `reload`) was typed there as it stood, and the rest ran on the
/// device passed through under the engineer's login. So an address is only
/// what an address or a host name is made of, and a user name holds nothing
/// a command line reads as more than a word.
pub fn check_words(user: &str, address: &str) -> Result<(), &'static str> {
    let word = |s: &str, extra: &[char]| {
        !s.is_empty()
            && s.len() <= 255
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
    };
    if !word(address, &['.', '_', ':', '-']) {
        return Err("what is written as its address is not an address or a host name");
    }
    // `DOMAIN\user` and `user@realm` are user names.
    if !word(user, &['.', '_', '-', '@', '\\', '+', '=']) {
        return Err("the user name holds something a command line would read as more than a name");
    }
    Ok(())
}

impl HopDialect {
    /// Every spelling.
    pub const ALL: [HopDialect; 4] = [
        HopDialect::OpenSsh,
        HopDialect::UserAtHost,
        HopDialect::CiscoDashL,
        HopDialect::FortiOs,
    ];

    /// The command that opens a session to `address` as `user`. OpenSSH is
    /// told not to touch the intermediate's `known_hosts` (so the hop
    /// leaves no trace on the device it passes through) and not to try a
    /// key or a dance this state machine does not drive; a network CLI
    /// keeps no user `known_hosts` file and takes none of that.
    pub fn ssh_command(self, user: &str, address: &str) -> String {
        match self {
            HopDialect::OpenSsh => format!(
                "ssh -o StrictHostKeyChecking=ask -o UserKnownHostsFile=/dev/null -o GlobalKnownHostsFile=/dev/null -o PreferredAuthentications=password,keyboard-interactive -o PubkeyAuthentication=no -o NumberOfPasswordPrompts=1 {user}@{address}"
            ),
            HopDialect::UserAtHost => format!("ssh {user}@{address}"),
            HopDialect::CiscoDashL => format!("ssh -l {user} {address}"),
            HopDialect::FortiOs => format!("execute ssh {user}@{address}"),
        }
    }

    /// [`Self::ssh_command`] for a device whose SSH answers on `port`, or
    /// `None` where the client of the device it is typed on is not known to
    /// take one: the same command without the port would reach whatever
    /// answers on 22 there, which can be another box.
    ///
    /// `client`: whose client the device it is typed on has.
    pub fn ssh_command_to(
        self,
        user: &str,
        address: &str,
        port: u16,
        client: SshClient,
    ) -> Option<String> {
        let plain = self.ssh_command(user, address);
        if port == 22 {
            return Some(plain);
        }
        match (self, client) {
            (HopDialect::OpenSsh, _) => Some(plain.replacen("ssh ", &format!("ssh -p {port} "), 1)),
            (HopDialect::FortiOs, _) => Some(format!("{plain} {port}")),
            (_, SshClient::Ios | SshClient::Eos) => {
                Some(format!("ssh -l {user} -p {port} {address}"))
            }
            (_, SshClient::IosXr) => {
                (port >= 1025).then(|| format!("ssh {address} port {port} username {user}"))
            }
            (_, SshClient::Junos) => Some(format!("ssh {user}@{address} port {port}")),
            (_, SshClient::Unread) => None,
        }
    }

    /// The command a run types on a device to reach the next one, where the
    /// run was pointed at `port` for every device it logs in to; and whether
    /// the command names that port. Where the client is not known to take
    /// one it is the command without, which reaches 22: the caller says so.
    pub fn ssh_command_in_run(
        self,
        user: &str,
        address: &str,
        port: u16,
        client: SshClient,
    ) -> (String, bool) {
        match self.ssh_command_to(user, address, port, client) {
            Some(command) => (command, true),
            None => (self.ssh_command(user, address), false),
        }
    }

    /// Leaving the hopped-into session: back to the device we came from.
    /// Every CLI built so far leaves with `exit`.
    pub fn exit_command(self) -> &'static str {
        "exit"
    }
}

/// `command`, an `ssh` spelled by [`HopDialect::ssh_command_to`] for `port`,
/// without the port: the same client, taken to 22. `None` where it names
/// none.
pub fn without_the_port(command: &str, port: u16) -> Option<String> {
    if let Some(rest) = command.strip_prefix(&format!("ssh -p {port} ")) {
        return Some(format!("ssh {rest}"));
    }
    for named in [format!(" -p {port} "), format!(" port {port} ")] {
        if command.contains(&named) {
            return Some(command.replacen(&named, " ", 1));
        }
    }
    // Junos's, and FortiOS's bare number after the address.
    command
        .strip_suffix(&format!(" port {port}"))
        .or_else(|| {
            command
                .strip_suffix(&format!(" {port}"))
                .filter(|rest| rest.starts_with("execute ssh ") && rest.contains('@'))
        })
        .map(str::to_string)
}

/// Which port a hop that landed went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HopPort {
    /// The one the command typed for it goes to.
    AsTyped,
    /// 22: nothing answered on the port the command named, and it was typed
    /// once more without one.
    Usual,
}

/// What the driver should do next, from the output so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HopAction {
    /// Nothing yet — read more from the channel.
    Wait,
    /// Send this line (a newline is added by the driver). Answering the
    /// fingerprint question.
    Send(String),
    /// Send the password for the device being reached, then a newline.
    SendPassword,
    /// The login landed: the next device has drawn its prompt.
    Landed,
    /// The login failed, with a reason safe to show (no device output).
    Failed(HopError),
}

/// Why a hop did not land. Each is a class, not a quote of the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HopError {
    /// The password was rejected, or too many prompts came.
    Rejected,
    /// The far device refused the connection or could not be reached.
    Unreachable,
    /// The far host's name did not resolve on the intermediate.
    Unresolved,
    /// The intermediate has no `ssh` client, or would not run it.
    NoClient,
    /// The far host's key check failed in a way `no` could not get past.
    HostKey,
}

impl HopError {
    pub fn describe(&self) -> &'static str {
        match self {
            HopError::Rejected => "the next device rejected the login",
            HopError::Unreachable => "the next device could not be reached from the one before it",
            HopError::Unresolved => {
                "the next device's name did not resolve on the device before it"
            }
            HopError::NoClient => "the device before it has no usable ssh client",
            HopError::HostKey => "the next device's host key could not be accepted",
        }
    }

    /// Whether a hop that named a port and failed so is typed once more
    /// without it: nothing answered on that port, or the client would not
    /// take one. A run's port may be a forward's to the first device alone,
    /// with the ones behind it on 22. Never after a login was refused or a
    /// key was in doubt: something answered on the port then.
    pub fn goes_again_without_a_port(&self) -> bool {
        matches!(self, HopError::Unreachable | HopError::NoClient)
    }
}

/// The most of what came back since the last thing sent that a hop keeps:
/// the driver cuts the front away past this ([`keep_tail`]). A login is a
/// notice and a prompt; what is longer than this is not one, and was read
/// through again in full for every piece that arrived.
pub const BUFFER_BYTES: usize = 64 * 1024;

/// How long nothing may follow words that read as a failure before the hop
/// is given up on as that failure, where no prompt has said the `ssh`
/// command ended. A prompt follows a failure, or a notice, at once.
pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(10);

/// Cuts `buffer` down to its last [`BUFFER_BYTES`], from the start of a
/// line where one begins inside them.
pub fn keep_tail(buffer: &mut String) {
    if buffer.len() <= BUFFER_BYTES {
        return;
    }
    let mut cut = buffer.len() - BUFFER_BYTES;
    while !buffer.is_char_boundary(cut) {
        cut += 1;
    }
    if let Some(line_end) = buffer[cut..].find('\n') {
        cut += line_end + 1;
    }
    buffer.drain(..cut);
}

/// The driver's state across reads. One hop; reset for the next.
#[derive(Debug, Default)]
pub struct Hop {
    answered_fingerprint: bool,
    /// The fingerprint the client showed with its question, if it did.
    shown_key: Option<String>,
    sent_password: bool,
    /// The prompt of the device we are hopping *from*, so its reappearance
    /// (the `ssh` command having failed and returned us to it) is not
    /// mistaken for the next device's prompt.
    from_prompt: String,
    /// The name that prompt gives the device, where it gives one: the same
    /// device back in another mode is still the device we came from.
    from_name: Option<String>,
}

impl Hop {
    /// `from_prompt` is the trimmed prompt line of the device the `ssh`
    /// command is being run on.
    pub fn new(from_prompt: &str) -> Self {
        let from_prompt = from_prompt.trim().to_string();
        let from_name = crate::cli::prompt_from_line(&from_prompt)
            .map(|p| p.hostname)
            .filter(|name| !name.is_empty());
        Hop {
            from_prompt,
            from_name,
            ..Hop::default()
        }
    }

    /// Whether the next device's SSH has answered: a question of its own,
    /// for its key or for the password, was answered.
    pub fn heard_from_the_next(&self) -> bool {
        self.answered_fingerprint || self.sent_password
    }

    /// The fingerprint of the next device's key, as the client it is
    /// reached with showed it beside its question. None where the client
    /// asks without one, or asks nothing.
    pub fn shown_key(&self) -> Option<&str> {
        self.shown_key.as_deref()
    }

    /// What to do, from everything seen since the last thing sent: the
    /// `ssh` command, the answer to the fingerprint question, the password.
    /// `buffer` is the rendered output (escape sequences already stripped).
    ///
    /// Words that read as a failure ("access denied", "connection closed")
    /// are a failure only once a prompt shows the `ssh` command has ended:
    /// the prompt of the device it was typed on, or, before any password
    /// was given, any prompt at all. The next device's own notice may hold
    /// the same words. Followed by its password question, or by its prompt
    /// once the password was given, they were a notice. Only finished
    /// lines are read for them; the line still being written is the
    /// prompt, the question, or not all there yet.
    pub fn advance(&mut self, buffer: &str) -> HopAction {
        let low = buffer.to_ascii_lowercase();
        let (finished, open) = match buffer.rfind('\n') {
            Some(at) => buffer.split_at(at + 1),
            None => ("", buffer),
        };
        let open_line = open.trim();

        // The password asked for again: the next device did not take it,
        // and it is not given a second time.
        if self.sent_password && asks_for_password(open) {
            return HopAction::Failed(HopError::Rejected);
        }

        let prompt = crate::cli::prompt_from_line(open_line);
        if let Some(class) = failure_in(&finished.to_ascii_lowercase()) {
            let back_where_we_were = !open_line.is_empty()
                && (open_line == self.from_prompt
                    || prompt
                        .as_ref()
                        .is_some_and(|p| self.from_name.as_deref() == Some(p.hostname.as_str())));
            if back_where_we_were || (!self.sent_password && prompt.is_some()) {
                return HopAction::Failed(class);
            }
        }
        // Nothing is typed while anything reads as a failure, the line
        // still being written included, unless it is the password to the
        // next device's own question, below.
        let reads_as_failure = failure_in(&low).is_some();

        // The fingerprint question, answered once, and only when the whole
        // of the fingerprint is there: the driver looks at it before the
        // answer goes out.
        if !self.answered_fingerprint && !reads_as_failure && asks_to_continue(&low) {
            let asks = open.contains(['?', '(', '[']);
            if open.to_ascii_lowercase().contains("fingerprint") && !asks {
                return HopAction::Wait;
            }
            self.shown_key = key_in(buffer);
            self.answered_fingerprint = true;
            return HopAction::Send("yes".into());
        }

        // The password prompt — but only the next device's. The line asks
        // for a password and ends at the colon, still being written. After
        // words that read as a failure it must be the line still being
        // written, and it is never answered where a host key is in doubt.
        if !self.sent_password {
            let asked = if reads_as_failure {
                !host_key_in_doubt(&low) && asks_for_password(open)
            } else {
                asks_for_password(buffer)
            };
            if asked {
                self.sent_password = true;
                return HopAction::SendPassword;
            }
        }

        // Landed: a prompt that is not the one we came from, drawn after we
        // sent the password (or after the fingerprint, for a key login we
        // are not driving but might still land). A device that sent us back
        // to the original prompt has not landed.
        //
        // A prompt is the line still being written, and one the session
        // can read: a finished line is output, and a banner's frame, or a
        // line of it that ends in `#` or `>`, was taken for the far
        // device's prompt, leaving the session with the name and the
        // privilege of the device it came from.
        if self.sent_password
            && !open_line.is_empty()
            && open_line != self.from_prompt
            && !asks_for_password(buffer)
            && prompt.is_some()
        {
            return HopAction::Landed;
        }

        HopAction::Wait
    }
}

/// The failure `buffer` names when nothing more is coming: the device went
/// quiet for [`SETTLE`], closed the session, or ran out of time. The line
/// still being written counts here, since nothing will finish it.
pub fn failure_when_nothing_follows(buffer: &str) -> Option<HopError> {
    failure_in(&buffer.to_ascii_lowercase())
}

/// What a client says when it will not go on for the far host's key.
const HOST_KEY: &[&str] = &[
    "host key verification failed",
    "no matching host key",
    "remote host identification has changed",
];

fn host_key_in_doubt(low: &str) -> bool {
    HOST_KEY.iter().any(|m| low.contains(m))
}

/// A failure class named in the output, if any.
fn failure_in(low: &str) -> Option<HopError> {
    const REJECTED: &[&str] = &[
        "permission denied",
        "access denied",
        "authentication failed",
        "too many authentication failures",
        "login incorrect",
    ];
    const UNREACHABLE: &[&str] = &[
        "connection refused",
        "connection timed out",
        "no route to host",
        "network is unreachable",
        "connection closed",
        "operation timed out",
        "unable to connect",
    ];
    const UNRESOLVED: &[&str] = &[
        "could not resolve",
        "name or service not known",
        "nodename nor servname",
        "name does not resolve",
    ];
    const NO_CLIENT: &[&str] = &[
        "command not found",
        "ssh: not found",
        "unknown command",
        "invalid input",
        "% unknown",
        "bad command",
    ];
    if REJECTED.iter().any(|m| low.contains(m)) {
        Some(HopError::Rejected)
    } else if UNRESOLVED.iter().any(|m| low.contains(m)) {
        Some(HopError::Unresolved)
    } else if host_key_in_doubt(low) {
        Some(HopError::HostKey)
    } else if UNREACHABLE.iter().any(|m| low.contains(m)) {
        Some(HopError::Unreachable)
    } else if NO_CLIENT.iter().any(|m| low.contains(m)) {
        Some(HopError::NoClient)
    } else {
        None
    }
}

/// The fingerprint a client prints of the key it was shown: `… key
/// fingerprint is SHA256:<base64>.`, or an older client's MD5 pairs.
fn key_in(buffer: &str) -> Option<String> {
    let after = |mark: &str| buffer.find(mark).map(|at| &buffer[at + mark.len()..]);
    if let Some(rest) = after("SHA256:") {
        let key: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/'))
            .collect();
        return (!key.is_empty()).then(|| format!("SHA256:{key}"));
    }
    after("fingerprint is ")?
        .split_whitespace()
        .next()
        .map(|w| w.trim_end_matches('.').to_string())
        .filter(|w| w.contains(':'))
}

fn asks_to_continue(low: &str) -> bool {
    low.contains("are you sure you want to continue connecting")
        || low.contains("(yes/no")
        || low.contains("fingerprint")
}

/// The last line is a password request: it mentions a password and ends at
/// the colon the device is waiting after.
fn asks_for_password(buffer: &str) -> bool {
    let Some(line) = last_nonempty(buffer) else {
        return false;
    };
    let t = line.trim_end();
    let low = t.to_ascii_lowercase();
    (low.ends_with("password:")
        || low.ends_with("password: ")
        || low.ends_with("passphrase:")
        || (low.contains("password for") && t.ends_with(':')))
        && !low.contains("password changed")
}

fn last_nonempty(buffer: &str) -> Option<&str> {
    buffer.lines().rev().find(|l| !l.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command that names a port is the same client's command without it;
    /// one that names none, or another, is not touched.
    #[test]
    fn the_port_is_taken_out_of_a_command_and_nothing_else() {
        for d in HopDialect::ALL {
            let plain = d.ssh_command("ops", "192.0.2.9");
            assert_eq!(without_the_port(&plain, 2222), None, "{plain}");
            for c in SshClient::ALL {
                let Some(named) = d.ssh_command_to("ops", "192.0.2.9", 2222, c) else {
                    continue;
                };
                let left = without_the_port(&named, 2222).unwrap();
                assert!(
                    // EOS, like IOS, is given the user with -l where a port is.
                    left == plain
                        || left == "ssh -l ops 192.0.2.9"
                        || left == "ssh 192.0.2.9 username ops"
                        || left == "ssh ops@192.0.2.9",
                    "{named}: {left}"
                );
                assert_eq!(without_the_port(&named, 22), None, "{named}");
            }
        }
        // An address that looks like the port is still the address.
        assert_eq!(without_the_port("ssh -l ops 2222", 2222), None);
    }

    /// A port is typed only where the client is known to take one; anywhere
    /// else there is no command, rather than one that reaches port 22.
    #[test]
    fn a_port_other_than_22_is_typed_or_the_hop_is_not_made() {
        let to = |d: HopDialect, port, client| d.ssh_command_to("ops", "192.0.2.9", port, client);
        for d in [
            HopDialect::OpenSsh,
            HopDialect::UserAtHost,
            HopDialect::CiscoDashL,
            HopDialect::FortiOs,
        ] {
            assert_eq!(
                to(d, 22, SshClient::Unread),
                Some(d.ssh_command("ops", "192.0.2.9"))
            );
        }
        let open = to(HopDialect::OpenSsh, 2222, SshClient::Unread).unwrap();
        assert!(open.starts_with("ssh -p 2222 -o ") && open.ends_with("ops@192.0.2.9"));
        // Each as its maker's command reference writes it.
        for (dialect, client, typed) in [
            (
                HopDialect::CiscoDashL,
                SshClient::Ios,
                "ssh -l ops -p 2222 192.0.2.9",
            ),
            (
                HopDialect::UserAtHost,
                SshClient::Eos,
                "ssh -l ops -p 2222 192.0.2.9",
            ),
            (
                HopDialect::UserAtHost,
                SshClient::Junos,
                "ssh ops@192.0.2.9 port 2222",
            ),
            (
                HopDialect::UserAtHost,
                SshClient::IosXr,
                "ssh 192.0.2.9 port 2222 username ops",
            ),
            (
                HopDialect::FortiOs,
                SshClient::Unread,
                "execute ssh ops@192.0.2.9 2222",
            ),
        ] {
            assert_eq!(to(dialect, 2222, client).as_deref(), Some(typed));
        }
        // IOS XR's client takes none below 1025.
        assert_eq!(to(HopDialect::UserAtHost, 830, SshClient::IosXr), None);
        // NX-OS's is documented without one, and nobody has read of others.
        assert_eq!(to(HopDialect::CiscoDashL, 2222, SshClient::Unread), None);
        assert_eq!(to(HopDialect::UserAtHost, 2222, SshClient::Unread), None);
    }

    /// A run's hop goes to the run's port where the client takes one, and
    /// is typed as it always was, said to name none, where it does not.
    #[test]
    fn a_runs_hop_names_the_runs_port_where_the_client_takes_one() {
        let typed =
            |d: HopDialect, port, client| d.ssh_command_in_run("ops", "192.0.2.9", port, client);
        assert_eq!(
            typed(HopDialect::CiscoDashL, 2222, SshClient::Ios),
            ("ssh -l ops -p 2222 192.0.2.9".to_string(), true)
        );
        assert_eq!(
            typed(HopDialect::CiscoDashL, 2222, SshClient::Unread),
            ("ssh -l ops 192.0.2.9".to_string(), false)
        );
        for client in [SshClient::Ios, SshClient::Unread] {
            assert_eq!(
                typed(HopDialect::CiscoDashL, 22, client),
                ("ssh -l ops 192.0.2.9".to_string(), true)
            );
        }
    }

    #[test]
    fn the_openssh_command_leaves_no_trace_and_forces_a_password() {
        let c = HopDialect::OpenSsh.ssh_command("netops", "198.51.100.4");
        assert!(c.contains("UserKnownHostsFile=/dev/null"), "{c}");
        // The question is asked, so the key is seen before it is accepted.
        assert!(c.contains("StrictHostKeyChecking=ask"));
        assert!(c.contains("PubkeyAuthentication=no") && c.contains("NumberOfPasswordPrompts=1"));
        assert!(c.ends_with("netops@198.51.100.4"));
    }

    #[test]
    fn only_a_name_and_an_address_are_typed_on_the_device_passed_through() {
        for (user, address) in [
            ("netops", "198.51.100.4"),
            ("LAB\\netops", "core-sw1.example.net"),
            ("netops@realm", "2001:db8::9"),
            ("svc_backup.2", "sw-1_a"),
        ] {
            assert_eq!(check_words(user, address), Ok(()), "{user} {address}");
        }
        for address in [
            "",
            "198.51.100.4; touch /tmp/x",
            "198.51.100.4\nreload",
            "198.51.100.4\r",
            "a b",
            "$(x)",
            "`x`",
            "a|b",
            "a&b",
            "a>b",
            "-oProxyCommand=x",
            "fe80::1%eth0",
            "a'b",
            "a\"b",
        ] {
            assert!(
                check_words("netops", address)
                    .unwrap_err()
                    .contains("address"),
                "{address:?}"
            );
        }
        for user in [
            "",
            "netops; reboot",
            "net ops",
            "-oProxyCommand=x",
            "a\nb",
            "a$b",
            "a`b",
            "a'b",
            "a|b",
        ] {
            assert!(
                check_words(user, "198.51.100.4")
                    .unwrap_err()
                    .contains("user name"),
                "{user:?}"
            );
        }
    }

    #[test]
    fn each_platform_spells_the_ssh_command_its_own_way() {
        assert_eq!(
            HopDialect::UserAtHost.ssh_command("admin", "10.0.0.9"),
            "ssh admin@10.0.0.9"
        );
        assert_eq!(
            HopDialect::CiscoDashL.ssh_command("admin", "10.0.0.9"),
            "ssh -l admin 10.0.0.9"
        );
        assert_eq!(
            HopDialect::FortiOs.ssh_command("admin", "10.0.0.9"),
            "execute ssh admin@10.0.0.9"
        );
        for d in [
            HopDialect::OpenSsh,
            HopDialect::UserAtHost,
            HopDialect::CiscoDashL,
            HopDialect::FortiOs,
        ] {
            assert_eq!(d.exit_command(), "exit");
        }
    }

    /// The dialect is picked from the platform the crawl identified.
    #[test]
    fn the_platform_decides_the_hop_command() {
        use crate::dialect::{hop_dialect_for, Family};
        assert_eq!(hop_dialect_for(Family::Cumulus), Some(HopDialect::OpenSsh));
        assert_eq!(hop_dialect_for(Family::Sonic), Some(HopDialect::OpenSsh));
        assert_eq!(hop_dialect_for(Family::Vyatta), Some(HopDialect::OpenSsh));
        assert_eq!(
            hop_dialect_for(Family::CiscoIos),
            Some(HopDialect::CiscoDashL)
        );
        assert_eq!(
            hop_dialect_for(Family::CiscoNxOs),
            Some(HopDialect::CiscoDashL)
        );
        assert_eq!(hop_dialect_for(Family::FortiOs), Some(HopDialect::FortiOs));
        assert_eq!(
            hop_dialect_for(Family::AristaEos),
            Some(HopDialect::UserAtHost)
        );
        assert_eq!(
            hop_dialect_for(Family::ArubaOsCx),
            Some(HopDialect::UserAtHost)
        );
        assert_eq!(hop_dialect_for(Family::Junos), Some(HopDialect::UserAtHost));
        assert_eq!(
            hop_dialect_for(Family::ArubaOsSwitch),
            Some(HopDialect::UserAtHost)
        );
        assert_eq!(hop_dialect_for(Family::PanOs), Some(HopDialect::UserAtHost));
        assert_eq!(hop_dialect_for(Family::Dell), Some(HopDialect::UserAtHost));
        // A wireless controller is not a transit device.
        assert_eq!(hop_dialect_for(Family::AireOs), None);
        assert_eq!(hop_dialect_for(Family::ArubaController), None);
        // An unrecognised CLI gets the most permissive network form.
        assert_eq!(
            hop_dialect_for(Family::Generic),
            Some(HopDialect::UserAtHost)
        );
    }

    /// A real capture: ssh from one switch to another. The
    /// banner, the fingerprint question, the password, the landing.
    #[test]
    fn an_ssh_from_a_switch_to_the_6200() {
        let mut h = Hop::new("netops@leaf-b02:mgmt:~$");
        // Banner and the fingerprint question.
        let a = h.advance("The authenticity of host '198.51.100.4' can't be established.\nED25519 key fingerprint is SHA256:Example.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ");
        assert_eq!(a, HopAction::Send("yes".into()));
        assert_eq!(h.shown_key(), Some("SHA256:Example"));
        // The nag and the password prompt.
        let a = h.advance("Warning: Permanently added '198.51.100.4'.\n\n (C) Copyright 2017-2026 Hewlett Packard Enterprise.\nnetops@198.51.100.4's password: ");
        assert_eq!(a, HopAction::SendPassword);
        // Still reading: last login lines, then the 6200's prompt.
        assert_eq!(h.advance("Last login: 2026-10-06 17:13:33\nUser \"netops\" has logged in 7 times in the past 30 days\n"), HopAction::Wait);
        assert_eq!(
            h.advance(
                "Last login: 2026-10-06 17:13:33\nUser \"netops\" has logged in 7 times\ncx-1# "
            ),
            HopAction::Landed
        );
    }

    /// A fingerprint still being written is not answered: what is compared
    /// is the whole of it.
    #[test]
    fn a_fingerprint_cut_off_by_a_read_is_waited_for() {
        let mut h = Hop::new("sw#");
        let first = "The authenticity of host '198.51.100.4' can't be established.\nED25519 key fingerprint is SHA256:Exa";
        assert_eq!(h.advance(first), HopAction::Wait);
        assert_eq!(
            h.advance(&format!(
                "{first}mple+/1.\nAre you sure you want to continue connecting (yes/no)? "
            )),
            HopAction::Send("yes".into())
        );
        assert_eq!(h.shown_key(), Some("SHA256:Example+/1"));
    }

    /// A banner is not a prompt. A line of it that ends in `#`, `>`, `$` or
    /// `%` was taken for the far device's prompt when a read ended on it,
    /// and the session went on with the prompt, the name and the privilege
    /// of the device it came from.
    #[test]
    fn a_banner_line_that_ends_like_a_prompt_is_not_a_landing() {
        let mut h = Hop::new("SW1#");
        assert_eq!(
            h.advance("admin@10.0.0.9's password: "),
            HopAction::SendPassword
        );
        let frame = "#".repeat(30);
        // The banner, whole, in a read of its own: the prompt has not come yet.
        let banner = format!(
            "\n{frame}\n<<< WARNING >>>\nDisk usage: 45%\nAuthorised use only #\n{frame}\n"
        );
        assert_eq!(h.advance(&banner), HopAction::Wait);
        // Nor on a line of it that the read happened to end inside.
        assert_eq!(
            h.advance(&format!("\n{frame}\nDisk usage: 45%")),
            HopAction::Wait
        );
        assert_eq!(h.advance(&format!("\n{frame}")), HopAction::Wait);
        // The prompt, when it is drawn, is the landing.
        assert_eq!(h.advance(&format!("{banner}cx-1# ")), HopAction::Landed);
    }

    #[test]
    fn a_key_login_with_no_fingerprint_prompt_still_lands() {
        let mut h = Hop::new("admin@core:~$");
        // A client that asks nothing: straight to the password.
        assert_eq!(
            h.advance("admin@10.0.0.9's password: "),
            HopAction::SendPassword
        );
        assert_eq!(h.advance("leaf01:~$ "), HopAction::Landed);
    }

    #[test]
    fn returning_to_the_same_prompt_is_not_a_landing() {
        let mut h = Hop::new("netops@leaf-b02:mgmt:~$");
        assert_eq!(
            h.advance("netops@198.51.100.4's password: "),
            HopAction::SendPassword
        );
        // A wrong password drops back to the switch's own prompt.
        assert_eq!(
            h.advance("Permission denied, please try again.\nnetops@leaf-b02:mgmt:~$ "),
            HopAction::Failed(HopError::Rejected)
        );
    }

    /// Each failure is told apart once the device the command was typed on
    /// is back at its prompt, which is what says the `ssh` command ended.
    #[test]
    fn every_failure_class_is_told_apart() {
        let f = |s: &str| {
            let mut h = Hop::new("sw#");
            h.advance(&format!("{s}\nsw# "))
        };
        assert_eq!(
            f("ssh: connect to host 10.0.0.9 port 22: Connection refused"),
            HopAction::Failed(HopError::Unreachable)
        );
        assert_eq!(
            f("ssh: connect to host 10.0.0.9 port 22: Connection timed out"),
            HopAction::Failed(HopError::Unreachable)
        );
        assert_eq!(
            f("ssh: Could not resolve hostname leaf99: Name or service not known"),
            HopAction::Failed(HopError::Unresolved)
        );
        assert_eq!(
            f("-bash: ssh: command not found"),
            HopAction::Failed(HopError::NoClient)
        );
        assert_eq!(
            f("% Unknown command or computer name"),
            HopAction::Failed(HopError::NoClient)
        );
        assert_eq!(
            f("Host key verification failed."),
            HopAction::Failed(HopError::HostKey)
        );
        assert_eq!(
            f("netops@host: Permission denied (publickey,password)."),
            HopAction::Failed(HopError::Rejected)
        );
        // A failure beats an otherwise-landable prompt in the same buffer.
        let mut h = Hop::new("sw#");
        h.advance("sw# x");
        assert_eq!(
            h.advance("Permission denied\nsw# "),
            HopAction::Failed(HopError::Rejected)
        );
    }

    /// Words that read as a failure are not one until a prompt follows
    /// them: the line may not be all there, and what follows says whether
    /// it was the client giving up or the next device's notice. Where
    /// nothing follows, the class they name is still the reason.
    #[test]
    fn words_that_read_as_a_failure_wait_for_what_follows_them() {
        let said = "ssh: connect to host 198.51.100.9 port 22: Connection refused";
        let mut h = Hop::new("sw#");
        // The line still being written.
        assert_eq!(h.advance(said), HopAction::Wait);
        // Finished, and nothing after it yet.
        assert_eq!(h.advance(&format!("{said}\n")), HopAction::Wait);
        assert_eq!(h.advance(&format!("{said}\n\n")), HopAction::Wait);
        // The prompt of the device the command was typed on.
        assert_eq!(
            h.advance(&format!("{said}\nsw# ")),
            HopAction::Failed(HopError::Unreachable)
        );
        // Nothing follows: the driver asks what was named, the line still
        // being written included.
        assert_eq!(
            failure_when_nothing_follows(said),
            Some(HopError::Unreachable)
        );
        assert_eq!(
            failure_when_nothing_follows(&format!("{said}\n")),
            Some(HopError::Unreachable)
        );
        assert_eq!(failure_when_nothing_follows("Last login: today\n"), None);
    }

    /// The next device's own notice may say "access denied" or "connection
    /// closed". Before its password question the words are a notice, and
    /// the password is given; after the password, followed by its prompt,
    /// they are a notice, and the hop has landed. Each used to fail the
    /// hop the moment it was read.
    #[test]
    fn a_notice_on_the_next_device_that_reads_as_a_failure_is_not_one() {
        let mut h = Hop::new("netops@leaf-b02:mgmt:~$");
        let notice = "This system is for authorised use only.\nAccess denied to anyone else; a connection closed without notice is logged.\n";
        // While the notice is read, nothing is typed.
        assert_eq!(h.advance(notice), HopAction::Wait);
        assert_eq!(
            h.advance(&format!("{notice}netops@198.51.100.4's password: ")),
            HopAction::SendPassword
        );
        // The driver starts afresh after what it sent. The same words after
        // the login, and then the next device's prompt.
        assert_eq!(h.advance(&format!("\n{notice}")), HopAction::Wait);
        assert_eq!(h.advance(&format!("\n{notice}cx-1# ")), HopAction::Landed);
    }

    /// The same words followed by the prompt of the device the command was
    /// typed on are the failure they read as: before a password was given,
    /// and after it, where that device is back in another mode as well.
    #[test]
    fn the_device_we_came_from_back_at_its_prompt_is_a_failure_not_a_landing() {
        let mut h = Hop::new("SW1>");
        assert_eq!(
            h.advance("% Connection refused by remote host\n\nSW1>"),
            HopAction::Failed(HopError::Unreachable)
        );

        let mut h = Hop::new("SW1>");
        assert_eq!(
            h.advance("admin@198.51.100.9's password: "),
            HopAction::SendPassword
        );
        // The prompt differs from the one the hop started at, and names
        // the same device: not the next device's.
        assert_eq!(
            h.advance("\n% Authentication failed\nSW1#"),
            HopAction::Failed(HopError::Rejected)
        );

        // Before any password, no other device's prompt can be drawn: a
        // prompt this hop does not know still ends the command.
        let mut h = Hop::new("");
        assert_eq!(
            h.advance("ssh: connect to host 198.51.100.9 port 22: No route to host\nedge-9$ "),
            HopAction::Failed(HopError::Unreachable)
        );
    }

    /// A password the next device asks for again was not taken: the hop
    /// fails as a refused login at once, and the password is not typed a
    /// second time.
    #[test]
    fn a_password_asked_for_again_is_a_refusal_and_is_not_answered_twice() {
        let mut h = Hop::new("SW1#");
        assert_eq!(h.advance("Password: "), HopAction::SendPassword);
        assert_eq!(
            h.advance("\nPassword: "),
            HopAction::Failed(HopError::Rejected)
        );

        let mut h = Hop::new("netops@leaf-b02:mgmt:~$");
        assert_eq!(
            h.advance("netops@198.51.100.4's password: "),
            HopAction::SendPassword
        );
        assert_eq!(
            h.advance("\nPermission denied, please try again.\nnetops@198.51.100.4's password: "),
            HopAction::Failed(HopError::Rejected)
        );
    }

    /// Where a client says the far host's key is in doubt, nothing is
    /// typed: no `yes` to a line that mentions a fingerprint, and no
    /// password, whatever is asked.
    #[test]
    fn nothing_is_typed_where_a_host_key_is_in_doubt() {
        let warning = "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\nThe fingerprint for the ED25519 key sent by the remote host is\nSHA256:Example.\n";
        let mut h = Hop::new("sw#");
        assert_eq!(h.advance(warning), HopAction::Wait);
        assert_eq!(
            h.advance(&format!(
                "{warning}Are you sure you want to continue connecting (yes/no)? "
            )),
            HopAction::Wait
        );
        assert_eq!(
            h.advance(&format!("{warning}netops@198.51.100.4's password: ")),
            HopAction::Wait
        );
        assert_eq!(
            h.advance(&format!("{warning}Host key verification failed.\nsw# ")),
            HopAction::Failed(HopError::HostKey)
        );
        // Words that read as a failure on the line still being written
        // hold a `yes` back too.
        let mut h = Hop::new("sw#");
        assert_eq!(
            h.advance("Connection closed by 198.51.100.4. Continue (yes/no)? "),
            HopAction::Wait
        );
    }

    /// What a hop keeps of the output is bounded: the front is cut away at
    /// the start of a line, never inside a character.
    #[test]
    fn what_a_hop_keeps_is_cut_to_its_last_lines() {
        let mut short = "a notice\ncx-1# ".to_string();
        keep_tail(&mut short);
        assert_eq!(short, "a notice\ncx-1# ");

        let line = "é".repeat(40) + "\n";
        let mut long = line.repeat(3 * BUFFER_BYTES / line.len());
        long.push_str("cx-1# ");
        assert!(long.len() > 2 * BUFFER_BYTES);
        keep_tail(&mut long);
        assert!(long.len() <= BUFFER_BYTES, "{}", long.len());
        assert!(long.len() > BUFFER_BYTES - 2 * line.len(), "{}", long.len());
        assert!(long.starts_with(&line), "it starts at the start of a line");
        assert!(long.ends_with("\ncx-1# "), "the end is what is kept");

        // One line longer than everything kept, and the cut falling inside
        // a character: it moves on to the character's edge.
        let mut one = "é".repeat(BUFFER_BYTES) + "a";
        keep_tail(&mut one);
        assert_eq!(one.len(), BUFFER_BYTES - 1);
        assert!(one.starts_with('é') && one.ends_with("éa"));
    }

    #[test]
    fn a_password_request_is_not_mistaken_for_a_prompt() {
        assert!(asks_for_password("user@host's password: "));
        assert!(asks_for_password("Password: "));
        assert!(!asks_for_password("some text, no colon"));
        let prompt = |line: &str| crate::cli::prompt_from_line(line).is_some();
        assert!(!prompt("netops@198.51.100.4's password:"));
        assert!(prompt("cx-1# "));
        assert!(prompt("netops@leaf-b02:mgmt:~$"));
        assert!(!prompt(
            "Please read the following carefully before you continue #"
        ));
    }
}
