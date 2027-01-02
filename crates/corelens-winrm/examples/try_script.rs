//! Runs the script on standard input on a real server, for checking this
//! crate against one. The login comes from the environment and is never
//! printed: WINRM_HOST, WINRM_USER, WINRM_PASSWORD, and WINRM_SECRET for a
//! value the script reads as `$Secret1` (a SecureString); WINRM_LIMIT in
//! seconds. It goes over HTTPS on 5986 with the server's certificate
//! checked; WINRM_HTTP=1 asks for HTTP on 5985 instead, for a network that
//! is trusted.
//!
//! The script reaches PowerShell as text on its standard input, so it may
//! span lines and may hold no empty line. WINRM_SECRET is no part of that
//! text: it is an environment variable of the remote shell, which a line
//! before the script reads into `$Secret1` and removes. It is one line,
//! and not empty. What is printed is what the
//! script wrote, its error text and its exit code, which is what there is
//! to compare with the same script run at the server's own prompt.

use std::io::Read;
use std::time::Duration;

use corelens_winrm::{Secret, Session, Transport};
use zeroize::Zeroizing;

#[tokio::main]
async fn main() {
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let mut script = String::new();
    std::io::stdin().read_to_string(&mut script).unwrap();
    let secrets: Vec<Secret> = std::env::var("WINRM_SECRET")
        .into_iter()
        .map(|v| Secret {
            name: "Secret1".into(),
            value: Zeroizing::new(v),
        })
        .collect();
    let limit = Duration::from_secs(var("WINRM_LIMIT").parse().unwrap_or(120));
    let transport = if var("WINRM_HTTP") == "1" {
        Transport::Http
    } else {
        Transport::https()
    };
    println!("over {}", transport.name());
    let mut s = match Session::connect(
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
    println!("logged in");
    match s.run(&script, &secrets, limit).await {
        Ok(o) => println!(
            "code {:?} ended {:?}\n--- out\n{}--- err\n{}",
            o.code, o.ended, o.stdout, o.stderr
        ),
        Err(e) => println!("run: {e}"),
    }
}
