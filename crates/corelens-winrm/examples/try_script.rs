//! Runs the script on standard input on a real server, for checking this
//! crate against one. The login comes from the environment and is never
//! printed: WINRM_HOST, WINRM_USER, WINRM_PASSWORD, and WINRM_SECRET for a
//! value the script reads as `$Secret1`; WINRM_LIMIT in seconds.

use std::io::Read;
use std::time::Duration;

use corelens_winrm::{Secret, Session, PORT};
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
    let mut s = match Session::connect(
        &var("WINRM_HOST"),
        PORT,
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
