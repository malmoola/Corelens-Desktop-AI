//! `--sandbox-check [address]`: what this program can still do inside the
//! Mac App Store's sandbox, tried one by one and printed.
//!
//! Built only with the `sandbox-check` feature, into the test build the
//! `mac-sandbox` workflow makes; no installer carries it. The sandbox is put
//! on a program by its entitlements when it starts, from Finder or from
//! Terminal alike, so running the app's own executable from Terminal with
//! this argument runs every check under the same rules the window would
//! have. Nothing here sends anything beyond loopback unless an address is
//! given, and then only a ping, a trace, two TCP connects and a name query
//! to that address.
//!
//! `--sandbox-check-bridge [seconds]` keeps the bridge an AI assistant's
//! `--mcp` reaches the window through open for that long and does nothing
//! else, so an `--mcp` started from outside, as an assistant starts it,
//! can be tried against it.
//!
//! Each line is `ok`, `DENIED` (the sandbox or the system refused it),
//! `FAIL` (it ran and did not work for another reason) or `info`.

use std::io::{ErrorKind, Write as _};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The argument that asks for the check.
pub const FLAG: &str = "--sandbox-check";

/// The argument that keeps the assistants' bridge open for a while.
pub const BRIDGE_FLAG: &str = "--sandbox-check-bridge";

/// For how many seconds the bridge is to be kept open, when the argument
/// list asks for that: a minute unless it says, ten at the most.
pub fn bridge_requested(args: &[String]) -> Option<u64> {
    let at = args.iter().position(|a| a == BRIDGE_FLAG)?;
    Some(
        args.get(at + 1)
            .and_then(|a| a.parse::<u64>().ok())
            .unwrap_or(60)
            .clamp(1, 600),
    )
}

/// What the check's bridge answers every call with.
const BRIDGE_ANSWER: &str = "the sandbox check's bridge answered";

/// The window's side of the bridge, as far as this check needs one.
struct Answers;

impl corelens_mcp::Backend for Answers {
    fn call<'a>(
        &'a self,
        _tool: &'a str,
        _arguments: serde_json::Value,
        _client: Option<&'a str>,
    ) -> corelens_mcp::BoxFuture<'a, corelens_mcp::Outcome> {
        Box::pin(async { corelens_mcp::Outcome::ok(BRIDGE_ANSWER) })
    }
}

/// The address to try beyond this machine, when the argument list asks for
/// the check: `Some(None)` for loopback only, `None` when it does not ask.
pub fn requested(args: &[String]) -> Option<Option<String>> {
    let at = args.iter().position(|a| a == FLAG)?;
    Some(args.get(at + 1).filter(|a| !a.starts_with('-')).cloned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Denied,
    Fail,
    Info,
}

impl Verdict {
    fn word(self) -> &'static str {
        match self {
            Verdict::Ok => "ok    ",
            Verdict::Denied => "DENIED",
            Verdict::Fail => "FAIL  ",
            Verdict::Info => "info  ",
        }
    }
}

/// An error from the system that means "not allowed", which is what the
/// sandbox answers with, as opposed to something that ran and failed.
pub fn is_denied(e: &std::io::Error) -> bool {
    e.kind() == ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(1) | Some(13))
}

fn io_verdict(e: &std::io::Error) -> Verdict {
    if is_denied(e) {
        Verdict::Denied
    } else {
        Verdict::Fail
    }
}

/// A program started and waited for, said in one line: how it ended and the
/// start of what it wrote. A program killed by a signal is reported as such:
/// a helper the sandbox will not let start (one not signed to inherit it)
/// dies on a trap before it writes anything.
fn ran(program: &str, args: &[&str], cwd: Option<&Path>) -> (Verdict, String) {
    let mut cmd = Command::new(program);
    cmd.args(args).env("LC_ALL", "C");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    match cmd.output() {
        Err(e) => (io_verdict(&e), format!("could not start {program}: {e}")),
        Ok(out) => {
            let said = String::from_utf8_lossy(if out.stdout.is_empty() {
                &out.stderr
            } else {
                &out.stdout
            })
            .trim()
            .lines()
            .take(2)
            .collect::<Vec<_>>()
            .join(" | ");
            let said: String = said.chars().take(160).collect();
            match out.status.code() {
                Some(0) => (Verdict::Ok, format!("exit 0: {said}")),
                Some(n) => (Verdict::Fail, format!("exit {n}: {said}")),
                None => {
                    #[cfg(unix)]
                    let how = {
                        use std::os::unix::process::ExitStatusExt;
                        format!("killed by signal {}", out.status.signal().unwrap_or(0))
                    };
                    #[cfg(not(unix))]
                    let how = "ended without an exit code".to_string();
                    (Verdict::Denied, format!("{how}: {said}"))
                }
            }
        }
    }
}

/// What a program wrote and how it ended, or that it was still going at
/// `limit` and was stopped: a converter that waits for something the
/// sandbox will never give it must not hold the rest of the check.
struct Ended {
    code: Option<i32>,
    signal: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    timed_out: bool,
}

fn run_within(
    program: &str,
    args: &[&str],
    stdin: Option<&[u8]>,
    limit: Duration,
) -> std::io::Result<Ended> {
    run_with(program, args, &[], stdin, limit)
}

/// The same, with variables of its own in its environment.
fn run_with(
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    stdin: Option<&[u8]>,
    limit: Duration,
) -> std::io::Result<Ended> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .envs(envs.iter().copied())
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Written and then kept open until the program has ended: an MCP
    // server ends when its input does, and the answer is still to come.
    let _input = stdin.and_then(|bytes| {
        let mut to = child.stdin.take()?;
        let _ = to.write_all(bytes);
        let _ = to.flush();
        Some(to)
    });
    let out = child.stdout.take().map(collect);
    let err = child.stderr.take().map(collect);
    let deadline = Instant::now() + limit;
    let (status, timed_out) = loop {
        match child.try_wait()? {
            Some(status) => break (Some(status), false),
            None if Instant::now() >= deadline && limit_may_pass(out.as_ref(), deadline) => {
                let _ = child.kill();
                break (child.wait().ok(), true);
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.and_then(|s| s.signal())
    };
    #[cfg(not(unix))]
    let signal = None;
    Ok(Ended {
        code: status.and_then(|s| s.code()),
        signal: if timed_out { None } else { signal },
        stdout: out.map(collected).unwrap_or_default(),
        stderr: err.map(collected).unwrap_or_default(),
        timed_out,
    })
}

/// What a program writes, gathered as it comes.
type Gathered = (
    Arc<std::sync::Mutex<Vec<u8>>>,
    std::sync::mpsc::Receiver<()>,
);

fn collect(mut from: impl std::io::Read + Send + 'static) -> Gathered {
    let all = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (ended, end) = std::sync::mpsc::channel();
    let into = Arc::clone(&all);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match from.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut all) = into.lock() {
                        all.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        }
        let _ = ended.send(());
    });
    (all, end)
}

/// How long the end of a program's output is waited for once it has ended.
const PIPE_GRACE: Duration = Duration::from_secs(2);

/// What was gathered once the program has ended. A program it started in
/// turn may still hold the pipe open, so the end of the pipe is waited
/// for two seconds and no longer.
fn collected((all, end): Gathered) -> Vec<u8> {
    let grace = PIPE_GRACE;
    let _ended = end.recv_timeout(grace).is_ok();
    #[cfg(test)]
    tests::PIPE_WAITS.with(|w| w.borrow_mut().push((grace, _ended)));
    all.lock().map(|all| all.clone()).unwrap_or_default()
}

/// The start of what a program wrote, on one line.
fn first_words(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim()
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join(" | ")
        .chars()
        .take(160)
        .collect()
}

/// How a bounded run ended, and its verdict when the ending is the whole
/// answer: a signal is the sandbox's refusal, as in [`ran`].
fn ending(e: &Ended, limit: Duration) -> (Verdict, String) {
    let said = first_words(if e.stdout.is_empty() {
        &e.stderr
    } else {
        &e.stdout
    });
    if e.timed_out {
        return (
            Verdict::Fail,
            format!(
                "still running after {} s and stopped: {said}",
                limit.as_secs()
            ),
        );
    }
    match (e.code, e.signal) {
        (Some(0), _) => (Verdict::Ok, format!("exit 0: {said}")),
        (Some(n), _) => (Verdict::Fail, format!("exit {n}: {said}")),
        (None, signal) => (
            Verdict::Denied,
            format!("killed by signal {}: {said}", signal.unwrap_or(0)),
        ),
    }
}

/// One way of asking a converter for the same thing.
struct Way<'a> {
    name: &'a str,
    flags: &'a [&'a str],
    envs: &'a [(&'a str, &'a str)],
}

/// Everything a program said, both streams, for a failure nobody has
/// explained yet.
fn all_it_said(e: &Ended) -> String {
    let part = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .trim()
            .lines()
            .take(6)
            .collect::<Vec<_>>()
            .join(" | ")
            .chars()
            .take(400)
            .collect::<String>()
    };
    format!("out [{}] err [{}]", part(&e.stdout), part(&e.stderr))
}

/// Whether a file is there, is not, or may not be looked at.
fn seen(path: &Path) -> Result<bool, std::io::Error> {
    match std::fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// `--mcp` started as an AI assistant starts it, asked for one tool and
/// read for the bridge's answer. The three lines are what a client sends.
fn mcp_round_trip(exe: &Path) -> (Verdict, String) {
    let asks = [
        serde_json::json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "sandbox-check", "version": "1" } } }),
        serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "corelens_status", "arguments": {} } }),
    ];
    let input: String = asks.iter().map(|a| format!("{a}\n")).collect();
    // It serves until its input ends, and the input is left open: the
    // limit is what ends it, and the answer is in what it wrote by then.
    let limit = Duration::from_secs(8);
    match run_within(
        &exe.to_string_lossy(),
        &["--mcp"],
        Some(input.as_bytes()),
        limit,
    ) {
        Err(e) => (io_verdict(&e), format!("could not start it: {e}")),
        Ok(ended) => {
            let wrote = String::from_utf8_lossy(&ended.stdout);
            let answer = wrote
                .lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .find(|v| v["id"] == 1);
            match answer
                .as_ref()
                .and_then(|v| v["result"]["content"][0]["text"].as_str())
            {
                Some(text) if text.contains(BRIDGE_ANSWER) => (
                    Verdict::Ok,
                    "an MCP client's call came back through the bridge".into(),
                ),
                Some(text) => (
                    Verdict::Fail,
                    format!(
                        "it answered, and not from the bridge: {}",
                        text.chars().take(200).collect::<String>()
                    ),
                ),
                None if ended.signal.is_some() => (Verdict::Denied, ending(&ended, limit).1),
                None => (
                    Verdict::Fail,
                    format!(
                        "no answer to the call; it wrote: {} | {}",
                        first_words(&ended.stdout),
                        first_words(&ended.stderr)
                    ),
                ),
            }
        }
    }
}

/// Keeps the bridge open for `seconds` and says where it is. The exit code
/// is 0 when it listened for the whole time.
pub fn hold_bridge(seconds: u64) -> i32 {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("could not start the async runtime: {e}");
            return 1;
        }
    };
    let data = crate::db::data_dir();
    let endpoint = corelens_mcp::bridge::endpoint(&data);
    println!(
        "Corelens Desktop AI sandbox check, the bridge, version {}",
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "{} sandbox: {}",
        Verdict::Info.word(),
        std::env::var("APP_SANDBOX_CONTAINER_ID").unwrap_or_else(|_| "not on".into())
    );
    println!(
        "{} TMPDIR: {}",
        Verdict::Info.word(),
        std::env::var("TMPDIR").unwrap_or_else(|_| "not set".into())
    );
    // What a program started from Finder is given to find others with.
    println!(
        "{} PATH: {}",
        Verdict::Info.word(),
        std::env::var("PATH").unwrap_or_else(|_| "not set".into())
    );
    println!(
        "{} bridge socket: {} ({} bytes)",
        Verdict::Info.word(),
        endpoint.address,
        endpoint.address.len()
    );
    let held = rt.block_on(async {
        let listening = corelens_mcp::bridge::listen(endpoint, Arc::new(Answers)).await?;
        println!("{} bridge listens: for {seconds} s", Verdict::Ok.word());
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        listening.stop().await;
        Ok::<(), std::io::Error>(())
    });
    match held {
        Ok(()) => 0,
        Err(e) => {
            println!("{} bridge listens: {e}", io_verdict(&e).word());
            1
        }
    }
}

struct Report {
    lines: Vec<String>,
}

impl Report {
    fn line(&mut self, v: Verdict, what: &str, detail: impl AsRef<str>) {
        let l = format!("{} {what}: {}", v.word(), detail.as_ref());
        println!("{l}");
        self.lines.push(l);
    }
}

/// The resources folder of the app this executable is in:
/// `Contents/MacOS/<exe>` to `Contents/Resources`.
fn resources_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.parent()?.join("Resources"))
}

/// Runs every check, prints each line as it is known, saves the report in
/// the data folder, and returns the process's exit code: 0 when it ran to
/// the end, whatever it found.
pub fn run(beyond: Option<String>) -> i32 {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("could not start the async runtime: {e}");
            return 1;
        }
    };
    let mut r = Report { lines: Vec::new() };
    println!(
        "Corelens Desktop AI sandbox check, version {}",
        env!("CARGO_PKG_VERSION")
    );

    // Is the sandbox on at all? Its container's id is in the environment of
    // every sandboxed process, and the home folder is the container.
    match std::env::var("APP_SANDBOX_CONTAINER_ID") {
        Ok(id) => r.line(Verdict::Ok, "sandbox", format!("on, container {id}")),
        Err(_) => r.line(Verdict::Fail, "sandbox", "APP_SANDBOX_CONTAINER_ID is not set: this process is not sandboxed, and nothing below says anything about the store"),
    }
    let home = std::env::var("HOME").unwrap_or_default();
    r.line(Verdict::Info, "home", &home);

    // Outside the container, a folder the person did not pick: refused.
    let user = std::env::var("USER").unwrap_or_default();
    let documents = PathBuf::from(format!("/Users/{user}/Documents"));
    match std::fs::read_dir(&documents) {
        Ok(_) => r.line(
            Verdict::Fail,
            "a folder not picked",
            format!(
                "{} could be listed: the sandbox is not holding",
                documents.display()
            ),
        ),
        Err(e) if is_denied(&e) => r.line(
            Verdict::Ok,
            "a folder not picked",
            format!("{} refused, as it should be", documents.display()),
        ),
        Err(e) => r.line(
            Verdict::Info,
            "a folder not picked",
            format!("{}: {e}", documents.display()),
        ),
    }

    // The data folder and the database in it.
    let data = crate::db::data_dir();
    let probe = data.join("sandbox-check.tmp");
    let wrote = std::fs::create_dir_all(&data)
        .and_then(|_| std::fs::write(&probe, b"x"))
        .and_then(|_| std::fs::read(&probe))
        .and_then(|_| std::fs::remove_file(&probe));
    match wrote {
        Ok(()) => r.line(
            Verdict::Ok,
            "data folder",
            format!("written and read at {}", data.display()),
        ),
        Err(e) => r.line(
            io_verdict(&e),
            "data folder",
            format!("{}: {e}", data.display()),
        ),
    }
    match crate::db::open(&data.join(crate::db::DB_FILE)) {
        Ok(_) => r.line(Verdict::Ok, "database", "opened"),
        Err(e) => r.line(Verdict::Fail, "database", e.to_string()),
    }
    let tmp = std::env::temp_dir().join("corelens-sandbox-check.tmp");
    match std::fs::write(&tmp, b"x").and_then(|_| std::fs::remove_file(&tmp)) {
        Ok(()) => r.line(
            Verdict::Ok,
            "temporary folder",
            std::env::temp_dir().display().to_string(),
        ),
        Err(e) => r.line(io_verdict(&e), "temporary folder", e.to_string()),
    }

    // A folder kept the way the store's build keeps a picked one: a
    // security-scoped bookmark made and opened again. Here it is the
    // container's own temporary folder; a picked one is tried by hand.
    match corelens_macos::bookmark(&std::env::temp_dir()).and_then(|b| corelens_macos::reopen(&b)) {
        Ok(back) => r.line(
            Verdict::Ok,
            "folder bookmark",
            format!("made and opened again: {}", back.path.display()),
        ),
        Err(e) => r.line(Verdict::Fail, "folder bookmark", e),
    }

    // The keychain: a test entry of its own, written, read and removed.
    match keyring::Entry::new("Corelens Desktop AI sandbox check", "check") {
        Err(e) => r.line(Verdict::Fail, "keychain", e.to_string()),
        Ok(entry) => {
            let round = entry
                .set_password("not-a-secret")
                .and_then(|_| entry.get_password())
                .and_then(|got| entry.delete_credential().map(|_| got));
            match round {
                Ok(got) if got == "not-a-secret" => r.line(
                    Verdict::Ok,
                    "keychain",
                    "an entry written, read back and removed",
                ),
                Ok(got) => r.line(
                    Verdict::Fail,
                    "keychain",
                    format!("read back something else ({} characters)", got.len()),
                ),
                Err(e) => r.line(Verdict::Fail, "keychain", e.to_string()),
            }
        }
    }

    // Pings: from this program over the ICMP socket, and by the system's
    // ping, to loopback and to the address given.
    let mut targets = vec!["127.0.0.1".to_string()];
    if let Some(t) = &beyond {
        targets.push(t.clone());
    }
    for t in &targets {
        let Ok(target) = corelens_probe::validate::parse_target(t) else {
            r.line(
                Verdict::Fail,
                "address",
                format!("{t} is not an address or a host name"),
            );
            continue;
        };
        #[cfg(unix)]
        match rt.block_on(corelens_probe::icmp_socket::ping(&target, 2_000)) {
            Ok(p) => r.line(
                if p.outcome.is_success() {
                    Verdict::Ok
                } else {
                    Verdict::Fail
                },
                &format!("ping from the app to {t}"),
                p.summary,
            ),
            Err(corelens_probe::icmp_socket::Refused(e)) => r.line(
                io_verdict(&e),
                &format!("ping from the app to {t}"),
                format!("the ICMP socket was refused: {e}"),
            ),
        }
        match rt.block_on(corelens_probe::icmp::ping_program(&target, 2_000)) {
            Ok(p) => r.line(
                if p.outcome.is_success() {
                    Verdict::Ok
                } else {
                    Verdict::Fail
                },
                &format!("system ping to {t}"),
                p.summary,
            ),
            // A ping that never came back is not known to be refused: the
            // word for that is the system's, when it gives one.
            Err(e) if e.outcome == corelens_probe::types::Outcome::Timeout => r.line(
                Verdict::Fail,
                &format!("system ping to {t}"),
                format!("{} (started, and no answer came back)", e.summary),
            ),
            Err(e) => r.line(Verdict::Denied, &format!("system ping to {t}"), e.summary),
        }
    }
    let trace_to = beyond.clone().unwrap_or_else(|| "127.0.0.1".into());
    #[cfg(unix)]
    if let Ok(target) = corelens_probe::validate::parse_target(&trace_to) {
        match rt.block_on(corelens_probe::icmp_socket::trace(&target, 15_000)) {
            Ok(t)
                if t.hops
                    .iter()
                    .any(|h| h.probes.iter().any(|p| p.host.is_some())) =>
            {
                r.line(
                    Verdict::Ok,
                    &format!("trace from the app to {trace_to}"),
                    format!("{} hops", t.hops.len()),
                )
            }
            Ok(t) => r.line(
                Verdict::Fail,
                &format!("trace from the app to {trace_to}"),
                format!("{} hops, none answered", t.hops.len()),
            ),
            Err(corelens_probe::icmp_socket::Refused(e)) => r.line(
                io_verdict(&e),
                &format!("trace from the app to {trace_to}"),
                format!("the ICMP socket was refused: {e}"),
            ),
        }
    }
    match rt.block_on(corelens_probe::run_traceroute(&trace_to, 15_000)) {
        Ok(t) if corelens_probe::traceroute::answered(&t) => r.line(
            Verdict::Ok,
            &format!("traceroute to {trace_to}"),
            format!("{} hops", t.hops.len()),
        ),
        Ok(t) => r.line(
            Verdict::Fail,
            &format!("traceroute to {trace_to}"),
            format!(
                "ran, {} hops, and nothing on the way answered",
                t.hops.len()
            ),
        ),
        Err(e) => r.line(Verdict::Denied, &format!("traceroute to {trace_to}"), e),
    }

    // The neighbour table, as the sweep reads it for MAC addresses.
    let (v, said) = ran("arp", &["-an"], None);
    r.line(v, "arp -an (MAC addresses in the sweep)", said);

    // Names: the system's resolver, and a multicast query of our own, as
    // the sweep sends them (mDNS, here to loopback or the address given).
    match rt.block_on(tokio::net::lookup_host(("localhost", 0))) {
        Ok(mut a) => r.line(
            Verdict::Ok,
            "name lookup (localhost)",
            a.next().map(|s| s.ip().to_string()).unwrap_or_default(),
        ),
        Err(e) => r.line(io_verdict(&e), "name lookup (localhost)", e.to_string()),
    }
    let multicast = rt.block_on(async {
        let sock = tokio::net::UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0))).await?;
        // An mDNS question for "_services._dns-sd._udp.local", PTR.
        let q: &[u8] =
            b"\0\0\0\0\0\x01\0\0\0\0\0\0\x09_services\x07_dns-sd\x04_udp\x05local\0\0\x0c\0\x01";
        sock.send_to(q, SocketAddr::from(([224, 0, 0, 251], 5353)))
            .await
    });
    match multicast {
        Ok(_) => r.line(
            Verdict::Ok,
            "multicast send (mDNS)",
            "sent; the first one may bring up the Local Network question",
        ),
        Err(e) => r.line(io_verdict(&e), "multicast send (mDNS)", e.to_string()),
    }
    if let Some(Ok(IpAddr::V4(ip))) = beyond.as_deref().map(str::parse::<IpAddr>) {
        let name = rt.block_on(corelens_probe::names::mdns_name(ip, 1_500));
        r.line(
            Verdict::Info,
            &format!("mDNS name of {ip}"),
            name.unwrap_or_else(|| "no answer (not an error by itself)".into()),
        );
    }

    // TCP to the address given: refused is fine (the network is open to
    // us), "not permitted" is the sandbox.
    if let Some(t) = &beyond {
        for port in [22u16, 443] {
            let res = rt.block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(3),
                    tokio::net::TcpStream::connect((t.as_str(), port)),
                )
                .await
            });
            match res {
                Ok(Ok(_)) => r.line(Verdict::Ok, &format!("TCP {t}:{port}"), "connected"),
                Ok(Err(e)) if e.kind() == ErrorKind::ConnectionRefused => r.line(
                    Verdict::Ok,
                    &format!("TCP {t}:{port}"),
                    "refused by the far end: the network is open to the app",
                ),
                Ok(Err(e)) => r.line(io_verdict(&e), &format!("TCP {t}:{port}"), e.to_string()),
                Err(_) => r.line(
                    Verdict::Info,
                    &format!("TCP {t}:{port}"),
                    "no answer in 3 s",
                ),
            }
        }
    }

    // The collector's Python, inside the app: started as the collector is.
    match resources_dir().map(|d| d.join("sidecar")) {
        Some(dir) if dir.join("bin/python").exists() => {
            let py = dir.join("bin/python");
            let py = py.to_string_lossy();
            let (v, said) = ran(
                &py,
                &["-c", "import sys; print(sys.version.split()[0])"],
                Some(&dir),
            );
            r.line(v, "collector Python", said);
            let (v, said) = ran(&py, &["-m", "corelens_sidecar", "--version"], Some(&dir));
            r.line(v, "collector package", said);
        }
        Some(dir) => r.line(
            Verdict::Info,
            "collector Python",
            format!("not in this build ({})", dir.display()),
        ),
        None => r.line(
            Verdict::Info,
            "collector Python",
            "the app's folder could not be found",
        ),
    }

    // The serial console's port list.
    match corelens_discover::console::ports() {
        Ok(p) => r.line(
            Verdict::Ok,
            "serial ports",
            if p.is_empty() {
                "none attached".to_string()
            } else {
                p.iter()
                    .map(|x| x.name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            },
        ),
        Err(e) => r.line(Verdict::Fail, "serial ports", e.to_string()),
    }

    // Programs the app starts for an external SSH client and stencils.
    // With nothing to open it prints its usage and exits 1: started is
    // what is asked here.
    let (v, said) = ran("/usr/bin/open", &[], None);
    let v = if v == Verdict::Fail && said.starts_with("exit ") {
        Verdict::Ok
    } else {
        v
    };
    r.line(v, "/usr/bin/open starts (external SSH client)", said);
    let (v, said) = ran("soffice", &["--version"], None);
    r.line(
        if v == Verdict::Fail && said.contains("No such file") {
            Verdict::Info
        } else {
            v
        },
        "soffice (stencil conversion)",
        said,
    );

    // The converters a stencil import uses, where a Mac has them: a
    // program of somebody else's, started from inside the sandbox, with a
    // real file to convert in the container's temporary folder.
    r.line(
        Verdict::Info,
        "PATH",
        std::env::var("PATH").unwrap_or_else(|_| "not set".into()),
    );
    let work = std::env::temp_dir().join("corelens-sandbox-check-converters");
    let _ = std::fs::remove_dir_all(&work);
    let laid = std::fs::create_dir_all(&work)
        .and_then(|_| {
            std::fs::write(
                work.join("sample.emf"),
                include_bytes!("../fixtures/sample.emf"),
            )
        })
        .and_then(|_| {
            std::fs::write(
                work.join("blue-box.vsdx"),
                include_bytes!("../fixtures/blue-box.vsdx"),
            )
        });
    if let Err(e) = &laid {
        r.line(
            io_verdict(e),
            "converters",
            format!("the files to convert could not be written: {e}"),
        );
    } else {
        let limit = Duration::from_secs(90);
        let soffice = "/Applications/LibreOffice.app/Contents/MacOS/soffice";
        match seen(Path::new(soffice)) {
            Ok(false) => r.line(
                Verdict::Info,
                "LibreOffice",
                format!("not installed at {soffice}"),
            ),
            Err(e) => r.line(
                io_verdict(&e),
                "LibreOffice",
                format!("{soffice} may not be looked at: {e}"),
            ),
            Ok(true) => {
                let profile = format!(
                    "-env:UserInstallation=file://{}",
                    work.join("profile").display()
                );
                match run_within(soffice, &[&profile, "--version"], None, limit) {
                    Err(e) => r.line(io_verdict(&e), "LibreOffice starts", e.to_string()),
                    Ok(e) => {
                        let (v, said) = ending(&e, limit);
                        r.line(v, "LibreOffice starts", said);
                    }
                }
                // The conversion, the way the app asks for it, and then
                // other ways of asking where that one draws nothing: with
                // the flags that keep it from waiting on anything, with
                // its home and temporary folder in the work folder, and
                // started by the system outside this sandbox.
                let emf = work.join("sample.emf").to_string_lossy().into_owned();
                let home = work.to_string_lossy().into_owned();
                let quiet = [
                    "--headless",
                    "--invisible",
                    "--norestore",
                    "--nolockcheck",
                    "--nologo",
                    "--nodefault",
                ];
                let ways = [
                    Way {
                        name: "as the app asks",
                        flags: &["--headless"],
                        envs: &[],
                    },
                    Way {
                        name: "with nothing to wait on",
                        flags: &quiet,
                        envs: &[],
                    },
                    Way {
                        name: "with its home in the work folder",
                        flags: &quiet,
                        envs: &[("HOME", &home), ("TMPDIR", &home)],
                    },
                ];
                let mut drew = false;
                for (
                    n,
                    Way {
                        name: way,
                        flags,
                        envs,
                    },
                ) in ways.iter().enumerate()
                {
                    if drew {
                        break;
                    }
                    let out_dir = work.join(format!("out{n}"));
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out = out_dir.to_string_lossy().into_owned();
                    let mut args: Vec<&str> = vec![&profile];
                    args.extend_from_slice(flags);
                    args.extend_from_slice(&["--convert-to", "svg", "--outdir", &out, &emf]);
                    let what = format!("LibreOffice converts an EMF, {way}");
                    match run_with(soffice, &args, envs, None, limit) {
                        Err(e) => r.line(io_verdict(&e), &what, e.to_string()),
                        Ok(e) => {
                            let (v, said) = ending(&e, limit);
                            drew = std::fs::read_to_string(out_dir.join("sample.svg"))
                                .map(|svg| svg.contains("<svg"))
                                .unwrap_or(false);
                            let v = if drew {
                                Verdict::Ok
                            } else if v == Verdict::Ok {
                                Verdict::Fail
                            } else {
                                v
                            };
                            let said = if drew {
                                format!("sample.svg written; {said}")
                            } else {
                                format!("no sample.svg; {said}; {}", all_it_said(&e))
                            };
                            r.line(v, &what, said);
                        }
                    }
                }
                if !drew {
                    // Asked of the system, which starts it as itself and
                    // not inside this sandbox, if it passes the arguments.
                    let out_dir = work.join("out-opened");
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out = out_dir.to_string_lossy().into_owned();
                    let what = "LibreOffice converts an EMF, started by the system";
                    match run_within(
                        "/usr/bin/open",
                        &[
                            "-n",
                            "-g",
                            "-a",
                            "/Applications/LibreOffice.app",
                            "--args",
                            "--headless",
                            "--convert-to",
                            "svg",
                            "--outdir",
                            &out,
                            &emf,
                        ],
                        None,
                        limit,
                    ) {
                        Err(e) => r.line(io_verdict(&e), what, e.to_string()),
                        Ok(e) => {
                            let (v, said) = ending(&e, limit);
                            let until = Instant::now() + Duration::from_secs(45);
                            let mut made = false;
                            while !made && Instant::now() < until {
                                made = out_dir.join("sample.svg").exists();
                                if !made {
                                    std::thread::sleep(Duration::from_millis(500));
                                }
                            }
                            let v = if made {
                                Verdict::Ok
                            } else if v == Verdict::Ok {
                                Verdict::Fail
                            } else {
                                v
                            };
                            r.line(
                                v,
                                what,
                                format!(
                                    "{}; open: {said}",
                                    if made {
                                        "sample.svg written"
                                    } else {
                                        "no sample.svg in 45 s"
                                    }
                                ),
                            );
                        }
                    }
                }
            }
        }
        let vsdx = work.join("blue-box.vsdx").to_string_lossy().into_owned();
        let mut found = false;
        for folder in ["/opt/homebrew/bin", "/usr/local/bin"] {
            let tool = format!("{folder}/vsd2xhtml");
            match seen(Path::new(&tool)) {
                Ok(false) => {}
                Err(e) => {
                    found = true;
                    r.line(
                        io_verdict(&e),
                        "libvisio's vsd2xhtml",
                        format!("{tool} may not be looked at: {e}"),
                    );
                }
                Ok(true) => {
                    found = true;
                    match run_within(&tool, &[&vsdx], None, limit) {
                        Err(e) => r.line(
                            io_verdict(&e),
                            "libvisio converts a Visio drawing",
                            format!("{tool}: {e}"),
                        ),
                        Ok(e) => {
                            let (v, said) = ending(&e, limit);
                            let drawn = String::from_utf8_lossy(&e.stdout).contains("<svg");
                            let v = if drawn {
                                Verdict::Ok
                            } else if v == Verdict::Ok {
                                Verdict::Fail
                            } else {
                                v
                            };
                            let said = if drawn {
                                format!("a drawing came back; {said}")
                            } else {
                                format!("no drawing; {said}; {}", all_it_said(&e))
                            };
                            r.line(
                                v,
                                "libvisio converts a Visio drawing",
                                format!("{tool}: {said}"),
                            );
                        }
                    }
                }
            }
        }
        if !found {
            r.line(
                Verdict::Info,
                "libvisio's vsd2xhtml",
                "not installed in /opt/homebrew/bin or /usr/local/bin",
            );
        }
    }
    let _ = std::fs::remove_dir_all(&work);

    // The chat's HTTP client, to a listener of this check's own on
    // loopback, which is also where a local model server is.
    let fetched = rt.block_on(async {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| (io_verdict(&e), format!("could not listen on loopback: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| (Verdict::Fail, e.to_string()))?
            .port();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request).await;
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
                    )
                    .await;
            }
        });
        let address = format!("http://127.0.0.1:{port}/");
        let client =
            crate::ai::provider::client(&address).map_err(|e| (Verdict::Fail, e.to_string()))?;
        let asked = tokio::time::timeout(Duration::from_secs(5), client.get(&address).send()).await;
        match asked {
            Err(_) => Err((Verdict::Fail, "no answer in 5 s".to_string())),
            Ok(Err(e)) => Err((Verdict::Fail, format!("{e:?}").chars().take(200).collect())),
            Ok(Ok(resp)) => Ok(resp.status().as_u16()),
        }
    });
    match fetched {
        Ok(200) => r.line(
            Verdict::Ok,
            "the chat's HTTP client (loopback)",
            "asked and answered",
        ),
        Ok(code) => r.line(
            Verdict::Fail,
            "the chat's HTTP client (loopback)",
            format!("status {code}"),
        ),
        Err((v, said)) => r.line(v, "the chat's HTTP client (loopback)", said),
    }

    // The bridge an AI assistant's `--mcp` reaches the window through:
    // where it is, whether it listens there, a call from this process, and
    // one from `--mcp` started as an assistant starts it.
    let endpoint = corelens_mcp::bridge::endpoint(&data);
    r.line(
        Verdict::Info,
        "TMPDIR",
        std::env::var("TMPDIR").unwrap_or_else(|_| "not set".into()),
    );
    r.line(
        Verdict::Info,
        "bridge socket",
        format!(
            "{} ({} bytes; a socket's name may be 103)",
            endpoint.address,
            endpoint.address.len()
        ),
    );
    match rt.block_on(corelens_mcp::bridge::listen(
        endpoint.clone(),
        Arc::new(Answers),
    )) {
        Err(e) => r.line(io_verdict(&e), "bridge listens", e.to_string()),
        Ok(listening) => {
            r.line(Verdict::Ok, "bridge listens", "bound, its key written");
            let client = corelens_mcp::bridge::Client {
                endpoint: endpoint.clone(),
            };
            let out = rt.block_on(corelens_mcp::Backend::call(
                &client,
                "corelens_status",
                serde_json::json!({}),
                Some("sandbox check"),
            ));
            let v = if !out.is_error && out.text.contains(BRIDGE_ANSWER) {
                Verdict::Ok
            } else {
                Verdict::Fail
            };
            r.line(
                v,
                "bridge call from this process",
                out.text.chars().take(200).collect::<String>(),
            );
            match std::env::current_exe() {
                Err(e) => r.line(
                    Verdict::Fail,
                    "--mcp through the bridge",
                    format!("this program's own path is not known: {e}"),
                ),
                Ok(exe) => {
                    let (v, said) = mcp_round_trip(&exe);
                    r.line(v, "--mcp through the bridge", said);
                }
            }
            rt.block_on(listening.stop());
        }
    }

    let saved = data.join("sandbox-check.txt");
    match std::fs::write(&saved, r.lines.join("\n") + "\n") {
        Ok(()) => println!("\nSaved as {}", saved.display()),
        Err(e) => println!("\nNot saved: {e}"),
    }
    0
}

/// Whether a program's limit may pass yet: always, outside the tests.
#[cfg(not(test))]
fn limit_may_pass(_: Option<&Gathered>, _: Instant) -> bool {
    true
}
#[cfg(test)]
use tests::limit_may_pass;

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How much a program run on this thread must have written before
        /// its limit is allowed to pass. A test that stops a program at its
        /// limit and checks what it wrote cannot otherwise tell a program
        /// that never started writing from one the machine had not yet run.
        static WRITTEN_FIRST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// For each output of a program run on this thread, once it had
        /// ended: how long the end of the pipe was waited for, and whether
        /// it came within that time.
        pub(super) static PIPE_WAITS: std::cell::RefCell<Vec<(Duration, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// How long past its limit a program that never writes what
    /// [`WRITTEN_FIRST`] asks for is waited for: a guard against a hang
    /// only, after which the limit passes and the test sees what is missing.
    const WRITTEN_FIRST_GUARD: Duration = Duration::from_secs(120);

    pub(super) fn limit_may_pass(out: Option<&Gathered>, deadline: Instant) -> bool {
        let want = WRITTEN_FIRST.with(|w| w.get());
        want == 0
            || out.is_some_and(|(all, _)| all.lock().map(|a| a.len() >= want).unwrap_or(true))
            || Instant::now() >= deadline + WRITTEN_FIRST_GUARD
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_check_runs_only_when_asked_for() {
        assert_eq!(requested(&args(&["corelens"])), None);
        assert_eq!(
            requested(&args(&["corelens", "--sandbox-check"])),
            Some(None)
        );
        assert_eq!(
            requested(&args(&["corelens", "--sandbox-check", "192.0.2.1"])),
            Some(Some("192.0.2.1".into()))
        );
        // A flag after it is not an address.
        assert_eq!(
            requested(&args(&["corelens", "--sandbox-check", "--other"])),
            Some(None)
        );
    }

    #[test]
    fn the_bridge_is_held_only_when_asked_for_and_never_for_long() {
        assert_eq!(bridge_requested(&args(&["corelens"])), None);
        assert_eq!(
            bridge_requested(&args(&["corelens", "--sandbox-check"])),
            None,
            "the check is not the bridge"
        );
        assert_eq!(
            requested(&args(&["corelens", "--sandbox-check-bridge", "30"])),
            None,
            "and the bridge is not the check"
        );
        assert_eq!(
            bridge_requested(&args(&["corelens", "--sandbox-check-bridge"])),
            Some(60)
        );
        assert_eq!(
            bridge_requested(&args(&["corelens", "--sandbox-check-bridge", "30"])),
            Some(30)
        );
        assert_eq!(
            bridge_requested(&args(&["corelens", "--sandbox-check-bridge", "86400"])),
            Some(600)
        );
        assert_eq!(
            bridge_requested(&args(&["corelens", "--sandbox-check-bridge", "0"])),
            Some(1)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_run_to_its_end_or_to_the_limit() {
        let limit = Duration::from_secs(20);
        // The limit passes only once `cat` has echoed its input, however
        // slowly the machine starts it.
        WRITTEN_FIRST.with(|w| w.set(b"given ".len()));
        let done = run_within(
            "sh",
            &["-c", "exec cat"],
            Some(b"given "),
            Duration::from_millis(600),
        );
        WRITTEN_FIRST.with(|w| w.set(0));
        let done = done.unwrap();
        // Its input is left open, so `cat` never ends: stopped at the limit,
        // with what it had written kept.
        assert!(done.timed_out);
        assert_eq!(
            String::from_utf8_lossy(&done.stdout),
            "given ",
            "what `cat` had written when it was stopped, two minutes past its limit at most"
        );
        assert_eq!(ending(&done, Duration::from_secs(1)).0, Verdict::Fail);
        // A program that leaves another one holding its output does not
        // hold the check: what was written is taken two seconds on, while
        // the one holding it is still running. The one left behind waits to
        // open a pipe only this test writes to, which it does after, so it
        // cannot end before the check has its answer; and the program's own
        // limit is an hour, so neither waiting for the holder nor waiting
        // out the limit can pass for the two seconds.
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("hold");
        assert!(std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());
        let fifo_arg = fifo.to_str().unwrap().to_string();
        let (sent, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let left = run_within(
                "sh",
                &[
                    "-c",
                    "read held < \"$1\" & printf 'left %s' $!; exit 0",
                    "sh",
                    &fifo_arg,
                ],
                None,
                Duration::from_secs(3600),
            );
            let waits = PIPE_WAITS.with(|w| w.take());
            let _ = sent.send((left, waits));
        });
        // A guard against a hang only: the answer is due two seconds after
        // `sh` ends, and the holder never ends until released below.
        let (left, waits) = got
            .recv_timeout(Duration::from_secs(120))
            .expect("the check waited for the program holding its output, or for its limit");
        let left = left.unwrap();
        let said = String::from_utf8_lossy(&left.stdout).into_owned();
        let holder = said
            .strip_prefix("left ")
            .unwrap_or_else(|| panic!("{said:?}"))
            .to_string();
        let still_running = std::process::Command::new("kill")
            .args(["-0", &holder])
            .status()
            .unwrap()
            .success();
        let _ = std::process::Command::new("kill").arg(&holder).status();
        assert_eq!(left.code, Some(0));
        assert!(!left.timed_out);
        assert!(
            still_running,
            "the program holding the output was still running when the check had its answer"
        );
        assert_eq!(
            waits,
            [
                (Duration::from_secs(2), false),
                (Duration::from_secs(2), false)
            ],
            "both outputs, still held, were waited for two seconds and no longer"
        );

        let ok = run_within("sh", &["-c", "echo hello"], None, limit).unwrap();
        assert_eq!(
            ending(&ok, limit),
            (Verdict::Ok, "exit 0: hello".to_string())
        );
        let failed = run_within("sh", &["-c", "echo no >&2; exit 3"], None, limit).unwrap();
        assert_eq!(
            ending(&failed, limit),
            (Verdict::Fail, "exit 3: no".to_string())
        );
        let killed = run_within("sh", &["-c", "kill -TRAP $$"], None, limit).unwrap();
        assert_eq!(ending(&killed, limit).0, Verdict::Denied);
        assert!(run_within("corelens-no-such-program", &[], None, limit).is_err());
    }

    #[test]
    fn a_file_is_there_or_is_not() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!seen(&dir.path().join("nothing")).unwrap());
        std::fs::write(dir.path().join("something"), b"x").unwrap();
        assert!(seen(&dir.path().join("something")).unwrap());
    }

    #[test]
    fn not_permitted_is_told_from_a_failure() {
        assert!(is_denied(&std::io::Error::from_raw_os_error(1)));
        assert!(is_denied(&std::io::Error::from_raw_os_error(13)));
        assert!(is_denied(&std::io::Error::from(
            ErrorKind::PermissionDenied
        )));
        assert!(!is_denied(&std::io::Error::from(
            ErrorKind::ConnectionRefused
        )));
        assert!(!is_denied(&std::io::Error::from(ErrorKind::NotFound)));
    }

    #[test]
    fn a_program_that_cannot_be_found_is_a_failure_and_one_that_runs_is_reported() {
        let (v, said) = ran("corelens-no-such-program", &[], None);
        assert_eq!(v, Verdict::Fail, "{said}");
        #[cfg(unix)]
        {
            let (v, said) = ran("sh", &["-c", "echo hello"], None);
            assert_eq!((v, said.as_str()), (Verdict::Ok, "exit 0: hello"));
            let (v, said) = ran("sh", &["-c", "kill -TRAP $$"], None);
            assert_eq!(v, Verdict::Denied, "{said}");
            assert!(said.starts_with("killed by signal 5"), "{said}");
        }
    }
}
