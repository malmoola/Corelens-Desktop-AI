//! `examples/compare_engines.rs`, the lab harness that collects one device
//! through the Rust session engine and then through the sidecar, run as a
//! person runs it against a fake IOS switch served by russh: what it
//! prints, how it ends, what it writes, and what the switch saw of it.
//!
//! Needs the development sidecar (`sidecar/.venv`, see sidecar/README.md)
//! or `CORELENS_SIDECAR_PYTHON`; without either each test says so and
//! passes, because `cargo test` must run on a machine with no Python.

use std::path::{Path, PathBuf};

use corelens_catalog::{verdict, Verdict};

mod fake_switch;
use fake_switch::{dev_sidecar, start_moving_on, start_tapped};

/// The harness's own source, so that its unit tests (how replies are
/// compared, what is never sent twice) run here. The example itself stays
/// an ordinary example: built as a program beside the tests, which is
/// what `harness()` starts.
#[allow(dead_code)]
#[path = "../examples/compare_engines.rs"]
mod harness_source;

/// The harness as built beside this test: in the profile's `examples/`,
/// above the test binary however deep Cargo put it.
fn harness() -> PathBuf {
    let name = if cfg!(windows) {
        "compare_engines.exe"
    } else {
        "compare_engines"
    };
    let here = std::env::current_exe().unwrap();
    here.ancestors()
        .skip(1)
        .map(|dir| dir.join("examples").join(name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| {
            panic!(
                "no compare_engines in an examples/ folder above {}",
                here.display()
            )
        })
}

/// What one run of the harness printed and how it ended.
struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Ran {
    fn lines(&self) -> Vec<&str> {
        self.stdout.lines().collect()
    }

    /// The report's line for `command`.
    fn line(&self, command: &str) -> &str {
        self.stdout
            .lines()
            .find(|l| {
                l.strip_prefix(command)
                    .is_some_and(|rest| rest.starts_with("  "))
            })
            .unwrap_or_else(|| panic!("no line for {command:?} in:\n{}", self.stdout))
    }
}

/// Run the harness against `port` on loopback in the folder `cwd`, with
/// `password` in the environment and `more` after the login's options.
async fn run_harness(cwd: &Path, port: u16, password: &str, more: &[&str]) -> Ran {
    let out = tokio::process::Command::new(harness())
        .args(["--host", "127.0.0.1", "--user", "reader", "--port"])
        .arg(port.to_string())
        .args(more)
        .env("CORELENS_CAPTURE_PASSWORD", password)
        .current_dir(cwd)
        .output()
        .await
        .expect("the harness starts");
    let ran = Ran {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    };
    // Shown when a test fails, and with `--nocapture`.
    println!("{}", ran.stdout);
    ran
}

/// Every file under `dir`, with its text.
fn files_under(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            out.push((path, text));
        }
    }
    out
}

/// What a session types to prepare the terminal and to leave, which is
/// not a command of the plan.
fn is_session_step(line: &str) -> bool {
    line.is_empty()
        || line == "exit"
        || line.starts_with("terminal length ")
        || line.starts_with("terminal width ")
}

/// The device fingerprinted and collected through each engine in turn:
/// every session named with the algorithms it agreed on, a line per
/// command, the totals per table, and `engines agree`. The switch saw one
/// session at a time and nothing but read-only commands, and nothing was
/// written to disk.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn both_engines_collect_a_fake_switch_one_after_the_other_and_agree() {
    if dev_sidecar().is_none() {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    }
    let (port, tap) = start_tapped().await;
    let cwd = tempfile::tempdir().unwrap();
    let ran = run_harness(cwd.path(), port, "correct-horse-fixture", &[]).await;
    assert_eq!(ran.code, Some(0), "stderr:\n{}", ran.stderr);
    assert_eq!(ran.lines().last().copied(), Some("engines agree"));

    // Each engine: the fingerprint pass's session, then the catalog's.
    for engine in ["rust", "sidecar"] {
        for os in ["generic", "cisco_ios"] {
            let opened = format!("{engine:<8} {os} session opened over ssh; key exchange ");
            assert!(
                ran.stdout.lines().any(|l| l.starts_with(&opened)
                    && l.contains(", host key ")
                    && l.contains(", cipher ")
                    && l.contains(", MAC ")),
                "no line starting {opened:?} in:\n{}",
                ran.stdout
            );
        }
        let collected = format!("{engine:<8} collected as cisco_ios: ");
        assert!(ran.stdout.contains(&collected), "{}", ran.stdout);
    }
    assert!(ran.stdout.contains("\nSSH algorithms: "), "{}", ran.stdout);

    // A command both read alike: status, lines, rows and time, twice, and no mark.
    let arp: Vec<&str> = ran.line("show ip arp").split_whitespace().collect();
    assert_eq!(arp[..3], ["show", "ip", "arp"]);
    assert_eq!((arp[3], arp[4], arp[5]), ("ok", "3", "2"), "{arp:?}");
    assert_eq!((arp[7], arp[8], arp[9]), ("ok", "3", "2"), "{arp:?}");
    assert_eq!(
        arp.len(),
        11,
        "a mark on a command both read alike: {arp:?}"
    );
    // One the switch refuses is refused to both.
    let refused = ran
        .stdout
        .lines()
        .filter(|l| l.split_whitespace().filter(|w| *w == "unsupported").count() == 2)
        .count();
    assert!(refused > 0, "{}", ran.stdout);
    // The probe that sets a capability flag is a line of its own.
    let probe: Vec<&str> = ran
        .line("probe: show ip protocols")
        .split_whitespace()
        .collect();
    assert_eq!((probe[4], probe[8]), ("ok", "ok"), "{probe:?}");
    // The totals per table, the same for both.
    let arp_total: Vec<&str> = ran.line("arp").split_whitespace().collect();
    assert_eq!(arp_total, ["arp", "2", "2"]);

    // No reply text, and no password, in what was printed.
    for text in [
        "0000.0000.0001",
        "FAKE0000001",
        "uptime is",
        "FAKE-COMMUNITY",
        "correct-horse-fixture",
    ] {
        assert!(
            !ran.stdout.contains(text) && !ran.stderr.contains(text),
            "{text} was printed"
        );
    }

    // One session at a time: two per engine, none begun before the last
    // line typed on the one before it.
    assert_eq!(tap.connections(), 4);
    assert_eq!(tap.offered(), 4, "one password per session");
    let order = tap.order();
    assert!(order.windows(2).all(|w| w[0] <= w[1]), "{order:?}");
    // Only what a session types to prepare the terminal, and read-only commands.
    let typed = tap.typed();
    assert!(typed.iter().any(|l| l == "show ip arp"), "{typed:?}");
    for line in typed.iter().filter(|l| !is_session_step(l)) {
        assert_eq!(verdict(line), Verdict::Ok, "{line:?} was typed: {typed:?}");
    }
    // Nothing on disk without `--out`.
    assert_eq!(
        files_under(cwd.path())
            .into_iter()
            .map(|f| f.0)
            .collect::<Vec<_>>(),
        Vec::<PathBuf>::new()
    );
}

/// A switch whose answers moved on between the two sessions: the uptime
/// in digits alone, the ARP table by a row. Each is marked at its line
/// and counted, the reply itself is never printed, and what `--out` keeps
/// is each engine's replies with their secrets removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replies_that_differ_are_marked_by_line_and_never_quoted() {
    if dev_sidecar().is_none() {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    }
    // Opened as its catalog: one session for each engine, the second moved on.
    let (port, tap) = start_moving_on(1).await;
    let cwd = tempfile::tempdir().unwrap();
    let ran = run_harness(
        cwd.path(),
        port,
        "correct-horse-fixture",
        &["--os", "cisco_ios", "--out", "kept"],
    )
    .await;
    assert_eq!(ran.code, Some(1), "stderr:\n{}", ran.stderr);
    assert_eq!(
        ran.lines().last().copied(),
        Some("engines differ: 2 commands")
    );
    assert!(
        ran.stdout
            .contains(" 0 sent by one engine only, 0 differ in status, 1 in rows, 1 in reply text alone (1 of those in digits alone)"),
        "{}",
        ran.stdout
    );
    // The uptime is the ninth line of the version reply; the new entry the
    // fourth of the ARP table.
    assert!(
        ran.line("show version")
            .ends_with("  text line 9 (digits alone)"),
        "{}",
        ran.line("show version")
    );
    let arp = ran.line("show ip arp");
    assert!(arp.ends_with("  rows, text line 4"), "{arp}");
    let counted: Vec<&str> = arp.split_whitespace().collect();
    assert_eq!((counted[4], counted[5]), ("3", "2"), "{counted:?}");
    assert_eq!((counted[8], counted[9]), ("4", "3"), "{counted:?}");
    assert_eq!(
        ran.line("arp").split_whitespace().collect::<Vec<_>>(),
        ["arp", "2", "3", "differs"]
    );
    for text in [
        "0000.0000.0077",
        "192.0.2.77",
        "uptime is",
        "19 minutes",
        "FAKE-COMMUNITY",
        "correct-horse-fixture",
    ] {
        assert!(
            !ran.stdout.contains(text) && !ran.stderr.contains(text),
            "{text} was printed"
        );
    }
    assert_eq!(tap.connections(), 2);
    let order = tap.order();
    assert!(order.windows(2).all(|w| w[0] <= w[1]), "{order:?}");

    // What was kept: the report as printed, each engine's replies and log.
    let kept = cwd.path().join("kept");
    assert_eq!(
        std::fs::read_to_string(kept.join("report.txt")).unwrap(),
        ran.stdout
    );
    let reply = |engine: &str, file: &str| {
        let path = kept.join(engine).join("127.0.0.1").join(file);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    assert!(!reply("rust", "show-ip-arp.txt").contains("192.0.2.77"));
    assert!(reply("sidecar", "show-ip-arp.txt").contains("192.0.2.77"));
    for engine in ["rust", "sidecar"] {
        let config = reply(engine, "show-running-config.txt");
        assert!(config.contains("hostname SW1"), "{config}");
        assert!(
            !config.contains("FAKE-COMMUNITY") && !config.contains("$1$FAKE"),
            "{config}"
        );
        assert!(kept.join(format!("{engine}.log")).is_file());
    }
    let files = files_under(cwd.path());
    assert!(files.iter().all(|(path, _)| path.starts_with(&kept)));
    for (path, text) in &files {
        assert!(
            !text.contains("correct-horse-fixture") && !text.contains("FAKE-COMMUNITY"),
            "{}",
            path.display()
        );
    }
}

/// A login the switch refuses is offered to it once: the harness stops
/// there, the second engine never dials, and nothing is compared.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_login_is_offered_once_and_nothing_else_is_tried() {
    if dev_sidecar().is_none() {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    }
    let (port, tap) = start_tapped().await;
    let cwd = tempfile::tempdir().unwrap();
    let ran = run_harness(cwd.path(), port, "not-the-fixture-password", &[]).await;
    assert_eq!(ran.code, Some(3), "stderr:\n{}", ran.stderr);
    assert!(
        ran.stdout
            .contains("rust     generic session not opened over ssh: auth"),
        "{}",
        ran.stdout
    );
    assert_eq!(
        ran.lines().last().copied(),
        Some("127.0.0.1 refused the login: it was not sent again, and nothing was compared")
    );
    assert!(
        !ran.stdout.contains("sidecar") && !ran.stdout.contains("engines "),
        "{}",
        ran.stdout
    );
    assert!(
        !ran.stdout.contains("not-the-fixture-password")
            && !ran.stderr.contains("not-the-fixture-password"),
        "the password was printed"
    );
    assert_eq!(tap.offered(), 1, "the refused password was offered again");
    assert_eq!(tap.connections(), 1);
    assert_eq!(tap.typed(), Vec::<String>::new());
    assert!(files_under(cwd.path()).is_empty());
}

/// Without a password in the environment nothing is dialled, and a
/// password given as an argument is refused as one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_is_never_an_argument() {
    let (port, tap) = start_tapped().await;
    let cwd = tempfile::tempdir().unwrap();
    let out = tokio::process::Command::new(harness())
        .args(["--host", "127.0.0.1", "--user", "reader", "--port"])
        .arg(port.to_string())
        .env_remove("CORELENS_CAPTURE_PASSWORD")
        .current_dir(cwd.path())
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("CORELENS_CAPTURE_PASSWORD"));
    let ran = run_harness(
        cwd.path(),
        port,
        "correct-horse-fixture",
        &["--password", "correct-horse-fixture"],
    )
    .await;
    assert_eq!(ran.code, Some(2));
    assert!(
        ran.stderr.contains("a password is never an argument"),
        "{}",
        ran.stderr
    );
    assert_eq!(tap.connections(), 0);
}
