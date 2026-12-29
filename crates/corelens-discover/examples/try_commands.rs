//! Runs a list of candidate commands against a real device and reports which
//! ones it understood.
//!
//! Adding a platform starts with finding out what it answers to. Guessing from
//! documentation and then wiring it in produces a crawler that fails silently
//! on hardware nobody tested; this asks the device.
//!
//!     CV_HOST=10.1.1.1 CV_USER=admin CV_PASS=... \
//!       CV_CMDS='get system status;get switch lldp neighbors-summary' \
//!         cargo run -p corelens-discover --example try_commands

use std::sync::Arc;
use std::time::Duration;

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Device, Secret, SshOptions, SshProgress};

/// Wording platforms use to say they did not understand.
fn rejected(output: &str) -> bool {
    let l = output.to_ascii_lowercase();
    [
        "command parse error",
        "unknown action",
        "invalid input detected",
        "% invalid",
        "syntax error",
        "command fail",
        "unknown command",
        "permission denied",
    ]
    .iter()
    .any(|m| l.contains(m))
}

#[tokio::main]
async fn main() {
    let host = std::env::var("CV_HOST").expect("set CV_HOST");
    let user = std::env::var("CV_USER").expect("set CV_USER");
    let pass = std::env::var("CV_PASS").expect("set CV_PASS");
    let port: u16 = std::env::var("CV_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(22);
    let commands: Vec<String> = std::env::var("CV_CMDS")
        .expect("set CV_CMDS, semicolon separated")
        .split(';')
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();

    let (tx, mut rx) = tokio::sync::mpsc::channel::<SshProgress>(32);
    tokio::spawn(async move { while rx.recv().await.is_some() {} });

    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let options = SshOptions {
        silent_wait: corelens_discover::ssh::SIGN_IN_WAIT,
        prompt_wait: None,
        port,
        // CV_CONNECT: seconds to wait for the banner; a PAN-OS management plane took 15.
        connect_timeout: Duration::from_secs(
            std::env::var("CV_CONNECT")
                .ok()
                .and_then(|t| t.parse().ok())
                .unwrap_or(10),
        ),
        auth_timeout: Duration::from_secs(90),
        // CV_TIMEOUT: seconds per command; a traceroute wants minutes.
        command_timeout: Duration::from_secs(
            std::env::var("CV_TIMEOUT")
                .ok()
                .and_then(|t| t.parse().ok())
                .unwrap_or(45),
        ),
        login_transcript: None,
        support_capture: None,
        refuse_windows: false,
        max_output_bytes: corelens_discover::ssh::DEFAULT_MAX_OUTPUT_BYTES,
    };
    let credentials = Credentials {
        username: user,
        password: Secret::new(pass),
        enable_password: std::env::var("CV_ENABLE").ok().map(Secret::new),
    };

    let mut device =
        match Device::connect(&host, &credentials, options, Arc::clone(&store), Some(tx)).await {
            Ok(d) => d,
            Err(e) => {
                println!("FAILED to connect: {e}");
                return;
            }
        };
    println!("prompt: {:?}\n", device.prompt.text);

    // CV_WATCH=1: each chunk as it arrives, timed, and what a timed-out
    // command had printed.
    let watching = std::env::var("CV_WATCH").is_ok();
    for command in commands {
        let started = std::time::Instant::now();
        if watching {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
            device.watch(Some(tx));
            tokio::spawn(async move {
                let began = std::time::Instant::now();
                while let Some(chunk) = rx.recv().await {
                    for line in chunk.lines().filter(|l| !l.trim().is_empty()) {
                        println!(
                            "    [{:>5.1}s] {}",
                            began.elapsed().as_secs_f32(),
                            line.trim_end()
                        );
                    }
                }
            });
        }
        let result = device.run(&command).await;
        if watching {
            device.watch(None);
            if result.is_err() {
                println!("    kept at the limit:\n{}", device.take_partial(&command));
            }
        }
        println!("({command}: {} ms)", started.elapsed().as_millis());
        match result {
            Ok(out) => {
                let trimmed = out.trim();
                if rejected(trimmed) {
                    println!(
                        "--- {command}\n    NOT UNDERSTOOD: {}",
                        trimmed.lines().next().unwrap_or("")
                    );
                } else {
                    println!(
                        "--- {command}\n    {} bytes, {} lines",
                        trimmed.len(),
                        trimmed.lines().count()
                    );
                    for line in trimmed.lines().take(400) {
                        println!("    | {line}");
                    }
                    if trimmed.lines().count() > 400 {
                        println!("    | ... {} more", trimmed.lines().count() - 400);
                    }
                }
            }
            Err(e) => println!("--- {command}\n    ERROR: {e}"),
        }
        println!();
    }
}
