//! A sidecar that speaks the contract and has no network: it answers
//! `open` for any host, `run` from a script keyed by command, `switch`,
//! `parse` and `close`. The Rust client and the collector are tested
//! against it, so `cargo test` needs no Python. Run by `spawn_fake()` in
//! the tests with `cargo run --example fake_sidecar`.
//!
//! The script: the environment variable `FAKE_SIDECAR_SCRIPT` names a JSON
//! file `{ "<cmd>": {"status": "ok", "raw": "...", "rows": [...]}, ... }`.
//! A command not in it is `unsupported`. `FAKE_SIDECAR_CONTEXTS` (a JSON
//! list) is what `open` reports as contexts, with kind `vdom`.
//!
//! An entry with `"stall": true` is never answered — a
//! command stuck on a device; `"crash_once": true` makes the process exit
//! the first time it is asked (a marker file beside the script remembers),
//! and answers it like any entry after that.
//!
//! Every request is noted, as it arrives, in a file beside the script
//! (`.requests`, one `op`, `run <cmd>` or `switch <context>` a line), by a thread that reads
//! them even while a stalled command holds the one that answers. A test can
//! then tell what the client asked of a sidecar stuck on a command.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

fn main() {
    let script: Value = std::env::var("FAKE_SIDECAR_SCRIPT")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    let contexts: Value = std::env::var("FAKE_SIDECAR_CONTEXTS")
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!([]));
    let requests = std::env::var("FAKE_SIDECAR_SCRIPT")
        .ok()
        .map(|p| std::path::PathBuf::from(p).with_extension("requests"));
    let (arrived, asked) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let Ok(req) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(path) = &requests {
                let op = req["op"].as_str().unwrap_or("");
                let noted = match req["cmd"].as_str() {
                    Some(cmd) if op == "run" => format!("run {cmd}\n"),
                    // Which context was entered; `-` is the way back out.
                    _ if op == "switch" => {
                        format!(
                            "switch {}\n",
                            req["context"]["name"].as_str().unwrap_or("-")
                        )
                    }
                    _ => format!("{op}\n"),
                };
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = file.write_all(noted.as_bytes());
                }
            }
            if arrived.send(req).is_err() {
                break;
            }
        }
    });
    let mut out = std::io::stdout();
    let mut sent: Vec<String> = Vec::new();
    for req in asked {
        let id = req["id"].clone();
        let op = req["op"].as_str().unwrap_or("");
        let session = req.get("session").cloned().unwrap_or(Value::Null);
        let reply = match op {
            "hello" => {
                json!({"id": id, "status": "ok", "sidecar": "fake", "protocol": 1, "templates_dir": req["templates_dir"]})
            }
            "open" => {
                let via: Vec<String> = req["via"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v["host"].as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                // Through 192.0.2.66 nothing lands, so the fall back to a direct session can be tested.
                if via.iter().any(|h| h == "192.0.2.66") {
                    json!({"id": id, "status": "error", "session": session, "error": "through 192.0.2.66: the next device could not be reached from the one before it"})
                } else if !via.is_empty() {
                    json!({"id": id, "status": "ok", "session": session, "device": req["host"], "prompt": "FAKE#", "contexts": [], "context_kind": null, "host_key": null, "host_key_first_seen": false, "via": via})
                } else
                // 192.0.2.23 answers telnet and nothing on SSH, so the fallback can be tested.
                if req["host"].as_str() == Some("192.0.2.23")
                    && req["transport"].as_str() != Some("telnet")
                {
                    json!({"id": id, "status": "timeout", "session": session, "error": "connection timed out"})
                } else
                // A password the fake does not like fails authentication, so the lockout rule can be tested.
                if req["auth"]["password"].as_str() == Some("wrong-password-fixture") {
                    json!({"id": id, "status": "auth", "session": session, "error": "authentication failed"})
                } else {
                    let kind = if contexts.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
                        json!("vdom")
                    } else {
                        Value::Null
                    };
                    json!({"id": id, "status": "ok", "session": session, "device": req["host"], "prompt": "FAKE#", "contexts": contexts, "context_kind": kind})
                }
            }
            "run" => {
                let cmd = req["cmd"].as_str().unwrap_or("");
                sent.push(cmd.to_string());
                if script
                    .get(cmd)
                    .and_then(|e| e.get("stall"))
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    // Said in a file beside the script, so a test can act once
                    // the command is stuck rather than guess when it is.
                    let _ = std::fs::write(
                        std::path::PathBuf::from(
                            std::env::var("FAKE_SIDECAR_SCRIPT").unwrap_or_default(),
                        )
                        .with_extension("stalled"),
                        cmd,
                    );
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
                // `"status_once": "timeout"`: that status the first time, the entry as written after.
                if let Some(once) = script
                    .get(cmd)
                    .and_then(|e| e.get("status_once"))
                    .and_then(Value::as_str)
                {
                    let marker = std::path::PathBuf::from(
                        std::env::var("FAKE_SIDECAR_SCRIPT").unwrap_or_default(),
                    )
                    .with_extension(format!("once-{}", cmd.replace(' ', "-")));
                    if !marker.exists() {
                        let _ = std::fs::write(&marker, "");
                        // `"once_extra"`: fields put beside the contract's in that reply.
                        let mut reply = json!({"id": id, "status": once, "session": session, "cmd": cmd, "rows": [], "raw": "", "duration_ms": 1, "error": "timed out; the session is closed"});
                        if let Some(extra) = script
                            .get(cmd)
                            .and_then(|e| e.get("once_extra"))
                            .and_then(Value::as_object)
                        {
                            for (k, v) in extra {
                                reply[k] = v.clone();
                            }
                        }
                        let _ = writeln!(out, "{}", reply);
                        let _ = out.flush();
                        continue;
                    }
                }
                if script
                    .get(cmd)
                    .and_then(|e| e.get("crash_once"))
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    let marker = std::path::PathBuf::from(
                        std::env::var("FAKE_SIDECAR_SCRIPT").unwrap_or_default(),
                    )
                    .with_extension("crashed");
                    if !marker.exists() {
                        let _ = std::fs::write(&marker, "");
                        std::process::exit(3);
                    }
                }
                match script.get(cmd) {
                    Some(entry) => {
                        json!({"id": id, "status": entry["status"].as_str().unwrap_or("ok"), "session": session, "cmd": cmd, "rows": entry.get("rows").cloned().unwrap_or(json!([])), "raw": entry["raw"].as_str().unwrap_or(""), "duration_ms": 3, "error": entry.get("error").cloned().unwrap_or(Value::Null)})
                    }
                    None => {
                        json!({"id": id, "status": "unsupported", "session": session, "cmd": cmd, "rows": [], "raw": "% Invalid input detected at '^' marker.", "duration_ms": 1, "error": "rejected by device"})
                    }
                }
            }
            "switch" => {
                json!({"id": id, "status": "ok", "session": session, "context": req["context"]["name"]})
            }
            "parse" => {
                json!({"id": id, "status": "ok", "rows": [{"parsed": req["parser"]}], "raw": req["raw"], "duration_ms": 1})
            }
            "close" => json!({"id": id, "status": "ok", "session": session, "sent": sent}),
            "quit" => {
                let _ = writeln!(out, "{}", json!({"id": id, "status": "ok"}));
                let _ = out.flush();
                return;
            }
            _ => json!({"id": id, "status": "error", "error": "unhandled"}),
        };
        let _ = writeln!(out, "{}", reply);
        let _ = writeln!(
            out,
            "{}",
            json!({"event": "log", "session": session, "level": "debug", "msg": op})
        );
        let _ = out.flush();
    }
}
