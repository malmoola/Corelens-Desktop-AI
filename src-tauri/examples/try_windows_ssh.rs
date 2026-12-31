//! Runs the script on standard input on a real Windows server over SSH,
//! for checking the application's own session against one. It uses the
//! same two files the application does: the text that goes to PowerShell
//! and the session that sends it.
//!
//! The login comes from the environment and is never printed: WINSSH_HOST,
//! WINSSH_USER (`EXAMPLE\name` or `name@example.net`), WINSSH_PASSWORD;
//! WINSSH_PORT where it is not 22; WINSSH_SECRET and WINSSH_SECRET2 for
//! values the script reads as `$Secret1` and `$Secret2` (SecureStrings);
//! WINSSH_LIMIT in seconds; WINSSH_STOP, the seconds after which the
//! script is given up on as it is when nobody waits for it any more.
//!
//! The script reaches PowerShell as text on its standard input. A secret
//! is no part of that text: it is handed to the line that starts
//! PowerShell, before the script, and is in no command line. What is
//! printed is what the script wrote, its error text, its exit code and
//! whether it was ended on the server, which is what there is to compare
//! with the same script run at the server's own prompt.
//!
//! The server's host key is taken as it is shown, once: this is a tool
//! for a server whose key is not yet known, and keeps nothing.

use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::SshOptions;
use zeroize::Zeroizing;

#[allow(dead_code)]
#[path = "../src/windows/script.rs"]
mod script;
#[allow(dead_code)]
#[path = "../src/windows/session.rs"]
mod session;

use session::{Secret, Session, Stop};

#[tokio::main]
async fn main() {
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    let secrets: Vec<Secret> = ["WINSSH_SECRET", "WINSSH_SECRET2"]
        .iter()
        .enumerate()
        .filter_map(|(i, name)| {
            std::env::var(name).ok().map(|v| Secret {
                name: format!("Secret{}", i + 1),
                value: Zeroizing::new(v),
            })
        })
        .collect();
    let limit = Duration::from_secs(var("WINSSH_LIMIT").parse().unwrap_or(120));
    let port = var("WINSSH_PORT").parse().unwrap_or(22);
    let store = Arc::new(Mutex::new(HostKeyStore::new()));
    let mut s = match Session::connect(
        &var("WINSSH_HOST"),
        SshOptions {
            port,
            ..SshOptions::default()
        },
        &var("WINSSH_USER"),
        &var("WINSSH_PASSWORD"),
        store,
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            println!("login: {e}");
            return;
        }
    };
    println!("logged in over SSH");
    let (stopper, mut stop) = Stop::pair();
    if let Ok(after) = var("WINSSH_STOP").parse::<u64>() {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(after)).await;
            stopper.stop();
            // Kept, so that the word stays given.
            std::future::pending::<()>().await;
        });
    }
    match s.run(&text, &secrets, limit, &mut stop).await {
        Ok(o) => println!(
            "code {:?} ended {:?} started {} left running {} cut {}\n--- out\n{}--- err\n{}",
            o.code, o.ended, o.started, o.left_running, o.cut, o.stdout, o.stderr
        ),
        Err(e) => println!("run: {e}"),
    }
    s.close().await;
}
