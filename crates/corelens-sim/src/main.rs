//! Serves a simulated network until Ctrl+C.
//!
//! ```text
//! corelens-sim <network folder> [--scenario <name>] [--port <port>] [--paging]
//! corelens-sim <network folder> --list
//! ```
//!
//! Point the app's crawl, collection, Diagnose or terminal at the addresses
//! it prints, on the port it prints, with the login it prints. `--paging`
//! makes every device page as its platform does by default until a session
//! turns it off.

use corelens_sim::{Network, Simulator};

fn usage() -> ! {
    eprintln!("usage: corelens-sim <network folder> [--scenario <name>] [--port <port>] [--paging] | --list");
    std::process::exit(2)
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(folder) = args.first() else { usage() };
    let mut scenario = None;
    let mut port = 2222u16;
    let mut list = false;
    let mut paging = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--scenario" => scenario = args.get(i + 1).cloned(),
            "--port" => {
                port = args
                    .get(i + 1)
                    .and_then(|p| p.parse().ok())
                    .unwrap_or_else(|| usage())
            }
            "--list" => {
                list = true;
                i += 1;
                continue;
            }
            "--paging" => {
                paging = true;
                i += 1;
                continue;
            }
            _ => usage(),
        }
        i += 2;
    }
    let net = Network::load(folder).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let net = if paging { net.paging_on() } else { net };
    if list {
        println!("{} — {}", net.spec.name, net.spec.description);
        for s in net.scenarios().unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        }) {
            println!("  {:<32} {}", s.name, s.fault);
        }
        return;
    }
    let scenario = scenario.map(|name| {
        net.scenario(&name).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        })
    });
    let sim = Simulator::start(&net, scenario.as_ref(), port)
        .await
        .unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        });
    println!(
        "{} ({} source), port {}",
        net.spec.name,
        net.spec.source,
        sim.port()
    );
    if let Some(s) = &scenario {
        println!("scenario {}: {}", s.name, s.fault);
        for (effect, why) in sim.effects_left_out() {
            println!("  effect {effect} left out: {why}");
        }
    }
    println!(
        "login {} / {}",
        net.spec.login.username, net.spec.login.password
    );
    for (name, addr) in sim.listening() {
        println!("  {name:<20} {}", addr.ip());
    }
    let _ = tokio::signal::ctrl_c().await;
    let asked = sim.asked();
    println!("{} commands were sent", asked.len());
}
