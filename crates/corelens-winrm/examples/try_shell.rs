//! Types into PowerShell on a real server and prints what comes back, byte
//! for byte, for learning how a typed-into session behaves there. The
//! login comes from the environment and is never printed: WINRM_HOST,
//! WINRM_USER, WINRM_PASSWORD; WINRM_HTTP=1 asks for HTTP on 5985.
//!
//! WINRM_WAIT is how long, in milliseconds, the server may hold a read.
//! Each line of standard input is one step: `>text` types the text and a
//! line end, `^C` sends Ctrl+C, a number waits that many milliseconds
//! while hearing. Every read is printed with the time it took.

use std::io::BufRead;
use std::time::{Duration, Instant};

use corelens_winrm::{Session, Shell, Transport};

async fn hear(shell: &mut Shell, wait: Duration, began: Instant) -> bool {
    let asked = Instant::now();
    match shell.hear(wait).await {
        Ok(h) => {
            println!(
                "[{:>6} ms, read took {:>5} ms] out {:?} err {:?} ended {:?}",
                began.elapsed().as_millis(),
                asked.elapsed().as_millis(),
                String::from_utf8_lossy(&h.out),
                String::from_utf8_lossy(&h.err),
                h.ended
            );
            h.ended.is_none()
        }
        Err(e) => {
            println!("hear: {e}");
            false
        }
    }
}

#[tokio::main]
async fn main() {
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let transport = if var("WINRM_HTTP") == "1" {
        Transport::Http
    } else {
        Transport::https()
    };
    let wait = Duration::from_millis(var("WINRM_WAIT").parse().unwrap_or(500));
    println!("over {}, wait {wait:?}", transport.name());
    let session = match Session::connect(
        &var("WINRM_HOST"),
        transport.port(),
        &transport,
        &var("WINRM_USER"),
        &var("WINRM_PASSWORD"),
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            println!("login: {e}");
            return;
        }
    };
    let mut shell = match session.shell().await {
        Ok(s) => s,
        Err(e) => {
            println!("shell: {e}");
            return;
        }
    };
    let began = Instant::now();
    let steps: Vec<String> = std::io::stdin()
        .lock()
        .lines()
        .map_while(Result::ok)
        .collect();
    let mut alive = true;
    for step in steps {
        if !alive {
            break;
        }
        println!("--- {step}");
        if let Some(text) = step.strip_prefix('>') {
            if let Err(e) = shell.send(format!("{text}\r\n").as_bytes()).await {
                println!("send: {e}");
                break;
            }
        } else if step == "^C" {
            if let Err(e) = shell.interrupt().await {
                println!("interrupt: {e}");
            }
        } else if let Ok(ms) = step.trim().parse::<u64>() {
            let until = Instant::now() + Duration::from_millis(ms);
            while alive && Instant::now() < until {
                alive = hear(&mut shell, wait, began).await;
            }
        }
    }
    shell.close().await;
    println!("closed");
}
