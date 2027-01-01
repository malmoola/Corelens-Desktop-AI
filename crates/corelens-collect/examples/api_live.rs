//! Runs a catalog's API collection against one device, the way a
//! collection's API phase does, and prints what each endpoint gave. A lab
//! harness: it only reads.
//!
//!     CORELENS_API_USER=… CORELENS_API_PASSWORD=… cargo run -p corelens-collect \
//!         --example api_live -- <os> <host[:port]> [--rows]
//!
//! `<os>` names the catalog (`aoscx`, `fortios`, `panos`). The password
//! (or token, or key) comes from the environment, never from an argument.
//! The certificate is trusted on first use for this run only and printed.
//! `--rows` prints every row as JSON.

use std::path::PathBuf;

use corelens_collect::api::{run_device, ApiKind, ApiLogin, PinPolicy};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(os), Some(host)) = (args.first(), args.get(1)) else {
        eprintln!("usage: api_live <os> <host[:port]> [--rows]");
        std::process::exit(2);
    };
    let rows = args.iter().any(|a| a == "--rows");
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let catalog =
        corelens_catalog::load::load_file(&repo.join(format!("resources/catalog/{os}.yaml")))
            .expect("catalog");
    let login = ApiLogin {
        username: std::env::var("CORELENS_API_USER").unwrap_or_default(),
        secret: std::env::var("CORELENS_API_PASSWORD").expect("CORELENS_API_PASSWORD"),
        port: None,
        kind: if os == "panos" {
            ApiKind::PanosKey
        } else {
            ApiKind::Rest
        },
    };
    // First contact shows the certificate and sends nothing; given back in
    // CORELENS_API_FINGERPRINT, it is approved.
    let policy =
        std::env::var("CORELENS_API_FINGERPRINT").map_or(PinPolicy::Unapproved, PinPolicy::Pinned);
    let run = run_device(&catalog, host, &login, policy).await;
    println!("certificate {}", run.fingerprint.as_deref().unwrap_or("-"));
    for r in &run.results {
        println!(
            "{:<12} {:>5} rows  {:<40} {}",
            r.outcome.status,
            r.outcome.rows.len(),
            r.cmd,
            r.outcome.error.as_deref().unwrap_or("")
        );
        if rows {
            for row in &r.outcome.rows {
                println!("    {row}");
            }
        }
    }
    for l in &run.log {
        println!("log: {l}");
    }
    if let Some(f) = &run.failure {
        println!("failed: {f}");
        std::process::exit(1);
    }
}
