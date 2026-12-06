//! A start that fails leaves a crash report and ends, rather than hanging
//! or vanishing without a word.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The data folder the binary will look in, under a scratch home.
fn data_dir(home: &std::path::Path) -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Corelens Desktop AI")
    } else {
        home.join("Corelens Desktop AI")
    }
}

#[test]
fn a_database_that_will_not_open_leaves_a_report_and_a_failed_exit() {
    let home = tempfile::tempdir().unwrap();
    let data = data_dir(home.path());
    std::fs::create_dir_all(&data).unwrap();
    // Not a database: opening it fails before any window is made.
    std::fs::write(
        data.join("corelens.db"),
        "this file is not a database ".repeat(200),
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_corelens-desktop-ai"))
        .env("XDG_DATA_HOME", home.path())
        .env("HOME", home.path())
        .env("LOCALAPPDATA", home.path())
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    let deadline = Instant::now() + Duration::from_secs(120);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("a start whose database will not open did not end");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(!status.success(), "{status:?}");
    let mut stderr = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut stderr).unwrap();

    let reports: Vec<_> = std::fs::read_dir(data.join("crash"))
        .expect("a crash folder")
        .flatten()
        .map(|e| e.path())
        .collect();
    assert_eq!(reports.len(), 1, "{reports:?}");
    let text = std::fs::read_to_string(&reports[0]).unwrap();
    for want in [
        "Thread: main",
        "At: src-tauri/src/main.rs:",
        "Message: could not open the local Corelens database",
        "Call stack",
        "Version: ",
    ] {
        assert!(text.contains(want), "{want} missing: {text}");
    }
    for (what, written) in [("report", &text), ("stderr", &stderr)] {
        for gone in ["/home/", "C:\\Users\\", "/Users/"] {
            assert!(!written.contains(gone), "{gone} in the {what}: {written}");
        }
    }
    let log = std::fs::read_to_string(data.join("logs/corelens.log")).unwrap();
    assert!(
        log.contains("[panic]") && log.contains("crash report"),
        "{log}"
    );
}
