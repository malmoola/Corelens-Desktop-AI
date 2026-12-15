//! Runs the real crawl against real equipment and prints what it found,
//! device by device: the crawler on its own, without the application around
//! it, for checking it against hardware.
//!
//!     CV_PASS=... cargo run -p corelens-discover --example crawl_live -- \
//!         --seeds 192.0.2.1,192.0.2.2 --user admin \
//!         [--max-hops 1] [--subnet-limit 192.0.2.0/24,198.51.100.0/24] \
//!         [--port 22] [--out /tmp/crawl-live]
//!
//! The password is read from `CV_PASS` and never from an argument: an
//! argument is in the shell's history, and in the process list for as long
//! as the run lasts. `CV_ENABLE` is the enable password where there is one.
//! `CV_USER2` with `CV_PASS2` (and `CV_ENABLE2`) is a further login tried
//! where the first is rejected, `CV_USER3` with `CV_PASS3` another, and so
//! on up to 9.
//!
//! It is the crawl the application runs, so it is read-only: it logs in and
//! asks what the crawl asks, and changes nothing. With `--max-hops 0`, the
//! default, only the seeds are logged in to; what they name is listed and
//! not followed.
//!
//! Nothing is written unless `--out` names a folder. Then the report goes
//! to `report.txt` there, each device's replies to `replies/`, redacted as
//! a support capture is, and the crawl's debug log to `debug.log`. No
//! secret is printed or written: every password given is replaced wherever
//! it occurs.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use corelens_discover::crawl::{
    crawl_from, CrawlEvent, CrawlOptions, CrawlResult, CrawledDevice, ReachedBy,
};
use corelens_discover::filter::DiscoveryFilter;
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, SshOptions};
use corelens_discover::support::SupportCapture;
use corelens_discover::types::{Neighbor, Protocol};
use corelens_probe::sweep::{parse_cidr, Cidr};
use tokio_util::sync::CancellationToken;

const USAGE: &str = "usage: CV_PASS=... crawl_live --seeds a,b,c --user NAME \
[--max-hops N] [--subnet-limit CIDR,CIDR] [--port N] [--out DIR]";

/// What the command line asked for.
#[derive(Debug, Clone)]
pub struct Args {
    pub seeds: Vec<String>,
    pub user: String,
    /// How far from a seed the crawl logs in. 0 is the seeds alone.
    pub max_hops: usize,
    /// Empty is no limit.
    pub subnet_limit: Vec<Cidr>,
    pub port: u16,
    /// The folder the report, the replies and the debug log are written to.
    pub out: Option<PathBuf>,
}

/// Reads the arguments after the program's name. A password given as an
/// argument is refused, whatever it is spelled as.
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut seeds = Vec::new();
    let mut user = None;
    let mut max_hops = 0usize;
    let mut subnet_limit = Vec::new();
    let mut port = 22u16;
    let mut out = None;
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let lower = flag.to_ascii_lowercase();
        if lower.contains("pass") || lower.contains("secret") || lower.contains("enable") {
            return Err(format!(
                "{flag}: a password is never an argument. Set CV_PASS (and CV_ENABLE, \
                 CV_PASS2 with CV_USER2) in the environment instead."
            ));
        }
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))
        };
        match flag.as_str() {
            "--seeds" => {
                seeds = value()?
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "--user" => user = Some(value()?),
            "--max-hops" => {
                let v = value()?;
                max_hops = v
                    .parse()
                    .map_err(|_| format!("--max-hops {v}: not a number"))?;
            }
            "--subnet-limit" => {
                for cidr in value()?.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    subnet_limit
                        .push(parse_cidr(cidr).map_err(|e| format!("--subnet-limit {cidr}: {e}"))?);
                }
            }
            "--port" => {
                let v = value()?;
                port = v.parse().map_err(|_| format!("--port {v}: not a port"))?;
            }
            "--out" => out = Some(PathBuf::from(value()?)),
            other => return Err(format!("{other}: not an option\n{USAGE}")),
        }
    }
    if seeds.is_empty() {
        return Err(format!("--seeds is needed\n{USAGE}"));
    }
    let user = user
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| format!("--user is needed\n{USAGE}"))?;
    Ok(Args {
        seeds,
        user,
        max_hops,
        subnet_limit,
        port,
        out,
    })
}

/// One login, as the environment gave it.
#[derive(Clone)]
pub struct Login {
    pub user: String,
    pub password: String,
    pub enable: Option<String>,
}

/// The run's logins: `--user` with `CV_PASS`, then `CV_USER2` with
/// `CV_PASS2` and on, for as long as both are set. `env` is how a variable
/// is read.
pub fn logins(user: &str, env: impl Fn(&str) -> Option<String>) -> Result<Vec<Login>, String> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let password =
        set("CV_PASS").ok_or("set CV_PASS to the password: it is not taken as an argument")?;
    let mut all = vec![Login {
        user: user.to_string(),
        password,
        enable: set("CV_ENABLE"),
    }];
    for n in 2..=9 {
        let (Some(user), Some(password)) =
            (set(&format!("CV_USER{n}")), set(&format!("CV_PASS{n}")))
        else {
            break;
        };
        all.push(Login {
            user,
            password,
            enable: set(&format!("CV_ENABLE{n}")),
        });
    }
    Ok(all)
}

fn credentials(login: &Login) -> Credentials {
    Credentials {
        username: login.user.clone(),
        password: Secret::new(login.password.clone()),
        enable_password: login.enable.clone().map(Secret::new),
    }
}

/// Every secret the run holds, to be taken out of anything it prints.
fn secrets_of(logins: &[Login]) -> Vec<String> {
    logins
        .iter()
        .flat_map(|l| [Some(l.password.clone()), l.enable.clone()])
        .flatten()
        .filter(|s| !s.is_empty())
        .collect()
}

/// The text with every secret replaced, longest first so that one secret
/// inside another does not leave the rest of it behind.
pub fn scrub(text: &str, secrets: &[String]) -> String {
    let mut ordered: Vec<&String> = secrets.iter().filter(|s| !s.is_empty()).collect();
    ordered.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mut out = text.to_string();
    for secret in ordered {
        out = out.replace(secret.as_str(), "[redacted]");
    }
    out
}

/// Runs the crawl and returns its report, scrubbed. With `--out`, the
/// replies and the report are written there as well.
pub async fn run(args: &Args, logins: &[Login]) -> Result<String, String> {
    let Some((first, more)) = logins.split_first() else {
        return Err("no login".into());
    };
    let secrets = secrets_of(logins);
    let mut ssh = SshOptions {
        port: args.port,
        connect_timeout: Duration::from_secs(8),
        auth_timeout: Duration::from_secs(60),
        command_timeout: Duration::from_secs(45),
        ..SshOptions::default()
    };
    if let Some(dir) = &args.out {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        ssh.support_capture = Some(Arc::new(SupportCapture::open(
            dir.join("replies"),
            secrets.clone(),
        )?));
    }
    let options = CrawlOptions {
        filter: DiscoveryFilter {
            subnets: args.subnet_limit.clone(),
            ..Default::default()
        },
        max_hops: args.max_hops,
        fallback_credentials: more.iter().map(credentials).collect(),
        ssh,
        ..Default::default()
    };
    let filter = options.filter.clone();

    // What is happening, on the error stream, so the report on the output
    // stream is the report alone.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<CrawlEvent>(1024);
    let progress = tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            match event {
                CrawlEvent::Visiting { address, hops } => eprintln!("  {address}: hop {hops}"),
                CrawlEvent::Reached(d) => eprintln!("  {}: {}", d.address, d.hostname),
                CrawlEvent::Failed { failure } => {
                    eprintln!("  {}: not logged in to", failure.address)
                }
                _ => {}
            }
        }
    });
    let began = std::time::Instant::now();
    let result = crawl_from(
        &args.seeds,
        credentials(first),
        options,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        tx,
        CancellationToken::new(),
    )
    .await;
    let _ = progress.await;

    let text = scrub(
        &report(args, logins, &filter, &result, began.elapsed()),
        &secrets,
    );
    if let Some(dir) = &args.out {
        let path = dir.join("report.txt");
        std::fs::write(&path, &text)
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        corelens_discover::support::owner_only(&path);
    }
    Ok(text)
}

fn or_dash(value: Option<&str>) -> &str {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("-")
}

/// How a device came to be in the result.
fn reached_by(d: &CrawledDevice) -> &'static str {
    match d.reached_by {
        ReachedBy::Ssh => "logged in",
        ReachedBy::Snmp => "identified over SNMP, not logged in to",
        ReachedBy::Reported => "described by its controller, not logged in to",
    }
}

fn neighbour_line(n: &Neighbor) -> String {
    format!(
        "    {} -> {} {} ({}){}",
        or_dash(n.local_interface.as_deref()),
        n.short_name,
        or_dash(n.remote_interface.as_deref()),
        n.discovered_by.label(),
        n.address().map(|a| format!(" {a}")).unwrap_or_default(),
    )
}

/// The report: the run in one line, each device in the result, then what
/// was not logged in to and why.
pub fn report(
    args: &Args,
    logins: &[Login],
    filter: &DiscoveryFilter,
    result: &CrawlResult,
    took: Duration,
) -> String {
    let mut out = String::new();
    let limit = if args.subnet_limit.is_empty() {
        "none".to_string()
    } else {
        args.subnet_limit
            .iter()
            .map(|c| format!("{}/{}", c.network(), c.prefix()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(
        out,
        "crawl from {} on port {}: at most {} hop(s), subnet limit {limit}, login {}{}",
        args.seeds.join(", "),
        args.port,
        args.max_hops,
        args.user,
        match logins.len() {
            0 | 1 => String::new(),
            n => format!(" and {} more", n - 1),
        },
    );
    let logged_in = result
        .devices
        .iter()
        .filter(|d| d.reached_by == ReachedBy::Ssh)
        .count();
    let _ = writeln!(
        out,
        "{} device(s), {logged_in} logged in to, {} failed, {} seen and not followed, in {}s{}",
        result.devices.len(),
        result.failures.len(),
        result.not_visited.len(),
        took.as_secs(),
        if result.cancelled { " (stopped)" } else { "" },
    );

    for d in &result.devices {
        let _ = writeln!(out, "\n{}", d.hostname);
        for (label, value) in [
            ("class", d.class.label()),
            ("model", or_dash(d.platform.as_deref())),
            ("version", or_dash(d.version.as_deref())),
            ("serial", or_dash(d.serial.as_deref())),
            ("address", d.probe_target.as_str()),
            ("reached", reached_by(d)),
            ("default next hop", or_dash(d.default_next_hop.as_deref())),
        ] {
            // A version is a paragraph on some platforms; its first line says it.
            let value = value.lines().next().unwrap_or("-");
            let _ = writeln!(out, "  {label:<17}{value}");
        }
        let _ = writeln!(out, "  neighbours ({})", d.neighbors.len());
        for n in &d.neighbors {
            let _ = writeln!(out, "{}", neighbour_line(n));
        }
        if !d.details.managed.is_empty() {
            let _ = writeln!(out, "  manages ({})", d.details.managed.len());
            for n in &d.details.managed {
                let _ = writeln!(out, "{}", neighbour_line(n));
            }
        }
        let mut per_port: BTreeMap<&str, usize> = BTreeMap::new();
        for a in &d.attached {
            *per_port.entry(a.port.as_str()).or_default() += 1;
        }
        let _ = writeln!(
            out,
            "  attached devices ({} on {} port(s))",
            d.attached.len(),
            per_port.len()
        );
        for (port, count) in per_port {
            let _ = writeln!(out, "    {port}: {count}");
        }
    }

    let _ = writeln!(out, "\nnot logged in to");
    let mut any = false;
    for f in &result.failures {
        any = true;
        let _ = writeln!(out, "  {}: {:?}: {}", f.address, f.kind, f.reason);
    }
    for d in result
        .devices
        .iter()
        .filter(|d| d.reached_by != ReachedBy::Ssh)
    {
        any = true;
        let _ = writeln!(out, "  {} ({}): {}", d.hostname, d.address, reached_by(d));
    }
    for n in &result.not_visited {
        any = true;
        let _ = writeln!(
            out,
            "  {} ({}): {}",
            n.short_name,
            or_dash(n.address()),
            why_not_followed(n, args, filter, result),
        );
    }
    if !any {
        let _ = writeln!(out, "  nothing: every device seen was logged in to");
    }
    out
}

/// Why a neighbour in the result was not logged in to, by the crawl's own
/// rules in the crawl's own order: the way out, the hop limit, then the
/// filter's reason.
fn why_not_followed(
    n: &Neighbor,
    args: &Args,
    filter: &DiscoveryFilter,
    result: &CrawlResult,
) -> String {
    if n.discovered_by == Protocol::DefaultRoute {
        return "the way out: a default route's public next hop is the provider's router".into();
    }
    // The nearest device that heard it, which is where it would be followed from.
    let heard_at = result
        .devices
        .iter()
        .filter(|d| {
            d.neighbors
                .iter()
                .chain(&d.details.managed)
                .any(|x| x.short_name == n.short_name)
        })
        .map(|d| d.hops)
        .min();
    if let Some(hop) = heard_at.map(|h| h + 1).filter(|h| *h > args.max_hops) {
        return format!("it would be hop {hop}, past --max-hops {}", args.max_hops);
    }
    filter.why_not_crawled(n).unwrap_or_else(|| {
        "nothing forbade it: none of its addresses was dialled, or it was reached under another"
            .into()
    })
}

#[tokio::main]
async fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let logins = match logins(&args.user, |name| std::env::var(name).ok()) {
        Ok(logins) => logins,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    // The crawl's own account of what it did, beside the report.
    let logging = args.out.as_ref().and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        corelens_discover::debuglog::start(&dir.join("debug.log"), "Corelens crawl_live").ok()
    });
    let outcome = run(&args, &logins).await;
    if logging.is_some() {
        corelens_discover::debuglog::stop();
    }
    match outcome {
        Ok(text) => {
            print!("{text}");
            if let Some(dir) = &args.out {
                eprintln!("written to {}", dir.display());
            }
        }
        Err(e) => {
            eprintln!("{}", scrub(&e, &secrets_of(&logins)));
            std::process::exit(1);
        }
    }
}
