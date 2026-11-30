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
//! Each line is `ok`, `DENIED` (the sandbox or the system refused it),
//! `FAIL` (it ran and did not work for another reason) or `info`.

use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The argument that asks for the check.
pub const FLAG: &str = "--sandbox-check";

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
            let said = String::from_utf8_lossy(if out.stdout.is_empty() { &out.stderr } else { &out.stdout }).trim().lines().take(2).collect::<Vec<_>>().join(" | ");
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
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("could not start the async runtime: {e}");
            return 1;
        }
    };
    let mut r = Report { lines: Vec::new() };
    println!("Corelens Desktop AI sandbox check, version {}", env!("CARGO_PKG_VERSION"));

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
        Ok(_) => r.line(Verdict::Fail, "a folder not picked", format!("{} could be listed: the sandbox is not holding", documents.display())),
        Err(e) if is_denied(&e) => r.line(Verdict::Ok, "a folder not picked", format!("{} refused, as it should be", documents.display())),
        Err(e) => r.line(Verdict::Info, "a folder not picked", format!("{}: {e}", documents.display())),
    }

    // The data folder and the database in it.
    let data = crate::db::data_dir();
    let probe = data.join("sandbox-check.tmp");
    let wrote = std::fs::create_dir_all(&data).and_then(|_| std::fs::write(&probe, b"x")).and_then(|_| std::fs::read(&probe)).and_then(|_| std::fs::remove_file(&probe));
    match wrote {
        Ok(()) => r.line(Verdict::Ok, "data folder", format!("written and read at {}", data.display())),
        Err(e) => r.line(io_verdict(&e), "data folder", format!("{}: {e}", data.display())),
    }
    match crate::db::open(&data.join(crate::db::DB_FILE)) {
        Ok(_) => r.line(Verdict::Ok, "database", "opened"),
        Err(e) => r.line(Verdict::Fail, "database", e.to_string()),
    }
    let tmp = std::env::temp_dir().join("corelens-sandbox-check.tmp");
    match std::fs::write(&tmp, b"x").and_then(|_| std::fs::remove_file(&tmp)) {
        Ok(()) => r.line(Verdict::Ok, "temporary folder", std::env::temp_dir().display().to_string()),
        Err(e) => r.line(io_verdict(&e), "temporary folder", e.to_string()),
    }

    // A folder kept the way the store's build keeps a picked one: a
    // security-scoped bookmark made and opened again. Here it is the
    // container's own temporary folder; a picked one is tried by hand.
    match corelens_macos::bookmark(&std::env::temp_dir()).and_then(|b| corelens_macos::reopen(&b)) {
        Ok(back) => r.line(Verdict::Ok, "folder bookmark", format!("made and opened again: {}", back.path.display())),
        Err(e) => r.line(Verdict::Fail, "folder bookmark", e),
    }

    // The keychain: a test entry of its own, written, read and removed.
    match keyring::Entry::new("Corelens Desktop AI sandbox check", "check") {
        Err(e) => r.line(Verdict::Fail, "keychain", e.to_string()),
        Ok(entry) => {
            let round = entry.set_password("not-a-secret").and_then(|_| entry.get_password()).and_then(|got| entry.delete_credential().map(|_| got));
            match round {
                Ok(got) if got == "not-a-secret" => r.line(Verdict::Ok, "keychain", "an entry written, read back and removed"),
                Ok(got) => r.line(Verdict::Fail, "keychain", format!("read back something else ({} characters)", got.len())),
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
            r.line(Verdict::Fail, "address", format!("{t} is not an address or a host name"));
            continue;
        };
        #[cfg(unix)]
        match rt.block_on(corelens_probe::icmp_socket::ping(&target, 2_000)) {
            Ok(p) => r.line(if p.outcome.is_success() { Verdict::Ok } else { Verdict::Fail }, &format!("ping from the app to {t}"), p.summary),
            Err(corelens_probe::icmp_socket::Refused(e)) => r.line(io_verdict(&e), &format!("ping from the app to {t}"), format!("the ICMP socket was refused: {e}")),
        }
        match rt.block_on(corelens_probe::icmp::ping_program(&target, 2_000)) {
            Ok(p) => r.line(if p.outcome.is_success() { Verdict::Ok } else { Verdict::Fail }, &format!("system ping to {t}"), p.summary),
            // A ping that never came back is not known to be refused: the
            // word for that is the system's, when it gives one.
            Err(e) if e.outcome == corelens_probe::types::Outcome::Timeout => r.line(Verdict::Fail, &format!("system ping to {t}"), format!("{} (started, and no answer came back)", e.summary)),
            Err(e) => r.line(Verdict::Denied, &format!("system ping to {t}"), e.summary),
        }
    }
    let trace_to = beyond.clone().unwrap_or_else(|| "127.0.0.1".into());
    #[cfg(unix)]
    if let Ok(target) = corelens_probe::validate::parse_target(&trace_to) {
        match rt.block_on(corelens_probe::icmp_socket::trace(&target, 15_000)) {
            Ok(t) if t.hops.iter().any(|h| h.probes.iter().any(|p| p.host.is_some())) => r.line(Verdict::Ok, &format!("trace from the app to {trace_to}"), format!("{} hops", t.hops.len())),
            Ok(t) => r.line(Verdict::Fail, &format!("trace from the app to {trace_to}"), format!("{} hops, none answered", t.hops.len())),
            Err(corelens_probe::icmp_socket::Refused(e)) => r.line(io_verdict(&e), &format!("trace from the app to {trace_to}"), format!("the ICMP socket was refused: {e}")),
        }
    }
    match rt.block_on(corelens_probe::run_traceroute(&trace_to, 15_000)) {
        Ok(t) if corelens_probe::traceroute::answered(&t) => r.line(Verdict::Ok, &format!("traceroute to {trace_to}"), format!("{} hops", t.hops.len())),
        Ok(t) => r.line(Verdict::Fail, &format!("traceroute to {trace_to}"), format!("ran, {} hops, and nothing on the way answered", t.hops.len())),
        Err(e) => r.line(Verdict::Denied, &format!("traceroute to {trace_to}"), e),
    }

    // The neighbour table, as the sweep reads it for MAC addresses.
    let (v, said) = ran("arp", &["-an"], None);
    r.line(v, "arp -an (MAC addresses in the sweep)", said);

    // Names: the system's resolver, and a multicast query of our own, as
    // the sweep sends them (mDNS, here to loopback or the address given).
    match rt.block_on(tokio::net::lookup_host(("localhost", 0))) {
        Ok(mut a) => r.line(Verdict::Ok, "name lookup (localhost)", a.next().map(|s| s.ip().to_string()).unwrap_or_default()),
        Err(e) => r.line(io_verdict(&e), "name lookup (localhost)", e.to_string()),
    }
    let multicast = rt.block_on(async {
        let sock = tokio::net::UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0))).await?;
        // An mDNS question for "_services._dns-sd._udp.local", PTR.
        let q: &[u8] = b"\0\0\0\0\0\x01\0\0\0\0\0\0\x09_services\x07_dns-sd\x04_udp\x05local\0\0\x0c\0\x01";
        sock.send_to(q, SocketAddr::from(([224, 0, 0, 251], 5353))).await
    });
    match multicast {
        Ok(_) => r.line(Verdict::Ok, "multicast send (mDNS)", "sent; the first one may bring up the Local Network question"),
        Err(e) => r.line(io_verdict(&e), "multicast send (mDNS)", e.to_string()),
    }
    if let Some(Ok(IpAddr::V4(ip))) = beyond.as_deref().map(str::parse::<IpAddr>) {
        let name = rt.block_on(corelens_probe::names::mdns_name(ip, 1_500));
        r.line(Verdict::Info, &format!("mDNS name of {ip}"), name.unwrap_or_else(|| "no answer (not an error by itself)".into()));
    }

    // TCP to the address given: refused is fine (the network is open to
    // us), "not permitted" is the sandbox.
    if let Some(t) = &beyond {
        for port in [22u16, 443] {
            let res = rt.block_on(async { tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect((t.as_str(), port))).await });
            match res {
                Ok(Ok(_)) => r.line(Verdict::Ok, &format!("TCP {t}:{port}"), "connected"),
                Ok(Err(e)) if e.kind() == ErrorKind::ConnectionRefused => r.line(Verdict::Ok, &format!("TCP {t}:{port}"), "refused by the far end: the network is open to the app"),
                Ok(Err(e)) => r.line(io_verdict(&e), &format!("TCP {t}:{port}"), e.to_string()),
                Err(_) => r.line(Verdict::Info, &format!("TCP {t}:{port}"), "no answer in 3 s"),
            }
        }
    }

    // The collector's Python, inside the app: started as the collector is.
    match resources_dir().map(|d| d.join("sidecar")) {
        Some(dir) if dir.join("bin/python").exists() => {
            let py = dir.join("bin/python");
            let py = py.to_string_lossy();
            let (v, said) = ran(&py, &["-c", "import sys; print(sys.version.split()[0])"], Some(&dir));
            r.line(v, "collector Python", said);
            let (v, said) = ran(&py, &["-m", "corelens_sidecar", "--version"], Some(&dir));
            r.line(v, "collector package", said);
        }
        Some(dir) => r.line(Verdict::Info, "collector Python", format!("not in this build ({})", dir.display())),
        None => r.line(Verdict::Info, "collector Python", "the app's folder could not be found"),
    }

    // The serial console's port list.
    match corelens_discover::console::ports() {
        Ok(p) => r.line(Verdict::Ok, "serial ports", if p.is_empty() { "none attached".to_string() } else { p.iter().map(|x| x.name.clone()).collect::<Vec<_>>().join(", ") }),
        Err(e) => r.line(Verdict::Fail, "serial ports", e.to_string()),
    }

    // Programs the app starts for an external SSH client and stencils.
    // With nothing to open it prints its usage and exits 1: started is
    // what is asked here.
    let (v, said) = ran("/usr/bin/open", &[], None);
    let v = if v == Verdict::Fail && said.starts_with("exit ") { Verdict::Ok } else { v };
    r.line(v, "/usr/bin/open starts (external SSH client)", said);
    let (v, said) = ran("soffice", &["--version"], None);
    r.line(if v == Verdict::Fail && said.contains("No such file") { Verdict::Info } else { v }, "soffice (stencil conversion)", said);

    let saved = data.join("sandbox-check.txt");
    match std::fs::write(&saved, r.lines.join("\n") + "\n") {
        Ok(()) => println!("\nSaved as {}", saved.display()),
        Err(e) => println!("\nNot saved: {e}"),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_check_runs_only_when_asked_for() {
        assert_eq!(requested(&args(&["corelens"])), None);
        assert_eq!(requested(&args(&["corelens", "--sandbox-check"])), Some(None));
        assert_eq!(requested(&args(&["corelens", "--sandbox-check", "192.0.2.1"])), Some(Some("192.0.2.1".into())));
        // A flag after it is not an address.
        assert_eq!(requested(&args(&["corelens", "--sandbox-check", "--other"])), Some(None));
    }

    #[test]
    fn not_permitted_is_told_from_a_failure() {
        assert!(is_denied(&std::io::Error::from_raw_os_error(1)));
        assert!(is_denied(&std::io::Error::from_raw_os_error(13)));
        assert!(is_denied(&std::io::Error::from(ErrorKind::PermissionDenied)));
        assert!(!is_denied(&std::io::Error::from(ErrorKind::ConnectionRefused)));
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
