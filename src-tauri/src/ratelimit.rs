//! How often the commands that send traffic may be started.
//!
//! Every one of them reaches out to a network: a validation session, a crawl,
//! a sweep, a backup run, a one-off check, a ping from a device. A bug in the
//! page — or anything that got a script into it — that called one in a loop
//! would scan or log into an estate as fast as it could. So each kind of job
//! may start only so many times in a sliding minute, generously above what a
//! person or the app's own queues do: a backup queue starts one run per group,
//! a path check one test per hop. Past the limit the command is refused with
//! how long to wait, and nothing is sent.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Job {
    Validation,
    Crawl,
    Sweep,
    Backup,
    ProbeTest,
    Traceroute,
    DevicePing,
    /// Opening an interactive terminal on a device.
    SshSession,
    /// Checking one saved credential against one device.
    CredentialTest,
    /// A traceroute run on a device.
    DeviceTraceroute,
    /// Asking a device which equal-cost leg it hashes a flow onto.
    DeviceHash,
    /// Asking the devices on a modeled path about one flow.
    LivePath,
    /// Asking one device what it is.
    DeviceInfo,
    /// One device asked who is on its ports, for a drawn diagram.
    DeviceLinks,
    /// A gateway's ARP table read over SNMP, for the address register.
    GatewayArp,
    /// A sweep's hosts asked over SNMP what they are.
    SweepSnmp,
    /// A diagnosis: every device of its scope is logged in to.
    Diagnose,
    /// One capture compared with what its device answers now: a login.
    CaptureCompare,
    /// An error the page reports to the app's log. Sends nothing, but a
    /// page failing in a loop would otherwise fill the log.
    ClientError,
    /// What a page that ended had noted, handed to the app's log by the
    /// page after it. Sends nothing; one a page start is all there is.
    PageNote,
}

impl Job {
    /// Starts allowed per window, and what the job is called in a message.
    fn limit(self) -> (usize, &'static str) {
        match self {
            Job::Validation => (10, "Validation"),
            Job::Crawl => (6, "A crawl"),
            Job::Sweep => (10, "A sweep"),
            Job::Backup => (30, "A backup"),
            // One device each; a person works down a device's captures.
            Job::CaptureCompare => (30, "A comparison with a device"),
            Job::ProbeTest => (120, "A test check"),
            Job::Traceroute => (20, "A traceroute"),
            Job::DevicePing => (30, "A ping from a device"),
            // A person opens a handful of tabs; a loop would open thousands.
            Job::SshSession => (30, "An SSH session"),
            // Checking a password is cheap and people do it in bursts while
            // they get it right; it still reaches a device, so it is counted.
            Job::CredentialTest => (40, "A credential test"),
            Job::DeviceTraceroute => (20, "A traceroute from a device"),
            Job::DeviceHash => (30, "An ECMP hash from a device"),
            // Each check logs into every device on the path.
            Job::LivePath => (10, "A live path check"),
            // One login each; a person documenting a site asks a rack at a time.
            Job::DeviceInfo => (120, "Reading a device's details"),
            // One a drawn device, and a diagram holds hundreds.
            Job::DeviceLinks => (600, "Reading a device's neighbours"),
            // A person reads a gateway's table a few times while filling a
            // register in.
            Job::GatewayArp => (30, "Reading a gateway's ARP table"),
            // Each one asks every ticked host of a sweep; a person runs it
            // once a sweep, again with another credential at most.
            Job::SweepSnmp => (10, "Identifying a sweep's hosts over SNMP"),
            // Each one logs in to every device of its scope.
            Job::Diagnose => (10, "A diagnosis"),
            // A broken panel fails once a render; the first few say what
            // broke, and the rest of a loop would only push older lines out.
            Job::ClientError => (30, "An error report from the page"),
            // One a page start; a window that starts over more often than
            // this in a minute has said what there is to say.
            Job::PageNote => (6, "A note from the page that ended"),
        }
    }
}

const WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct RateLimiter {
    starts: Mutex<HashMap<Job, VecDeque<Instant>>>,
}

impl RateLimiter {
    /// Counts a start of `job`, or refuses it with how long until one is free.
    pub fn allow(&self, job: Job) -> Result<(), String> {
        self.allow_at(job, Instant::now())
    }

    fn allow_at(&self, job: Job, now: Instant) -> Result<(), String> {
        let (max, name) = job.limit();
        let mut starts = self.starts.lock().map_err(|e| e.to_string())?;
        let recent = starts.entry(job).or_default();
        while recent
            .front()
            .is_some_and(|t| now.duration_since(*t) >= WINDOW)
        {
            recent.pop_front();
        }
        if recent.len() >= max {
            let oldest = *recent.front().expect("full, so not empty");
            let wait = WINDOW
                .saturating_sub(now.duration_since(oldest))
                .as_secs()
                .max(1);
            return Err(format!(
                "{name} was started {max} times in the last minute, which is more than a person does. Wait {wait} s and try again."
            ));
        }
        recent.push_back(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_is_refused_and_the_window_slides() {
        let limiter = RateLimiter::default();
        let t0 = Instant::now();
        for i in 0..6 {
            assert!(
                limiter
                    .allow_at(Job::Crawl, t0 + Duration::from_secs(i))
                    .is_ok(),
                "start {i}"
            );
        }
        let refused = limiter
            .allow_at(Job::Crawl, t0 + Duration::from_secs(10))
            .unwrap_err();
        assert!(
            refused.contains("A crawl was started 6 times") && refused.contains("Wait 50 s"),
            "{refused}"
        );
        // Another kind of job is counted on its own.
        assert!(limiter
            .allow_at(Job::Sweep, t0 + Duration::from_secs(10))
            .is_ok());
        // A minute after the first start, one is free again — and only one.
        assert!(limiter
            .allow_at(Job::Crawl, t0 + Duration::from_secs(60))
            .is_ok());
        assert!(limiter
            .allow_at(Job::Crawl, t0 + Duration::from_secs(60))
            .is_err());
    }

    /// Every command that sends a saved login to a device is counted, so
    /// that a loop in the page cannot walk an estate. Two were not: one
    /// reads a gateway's ARP table with a saved community as often as it is
    /// called, the other logs in to every device of a scope. Read from the
    /// source, so that the count cannot be dropped without this saying so.
    #[test]
    fn the_commands_that_take_a_saved_login_to_a_device_are_counted() {
        for (file, source, command) in [
            (
                "discovery.rs",
                include_str!("discovery.rs"),
                "pub async fn read_gateway_arp(",
            ),
            (
                "diagnose/mod.rs",
                include_str!("diagnose/mod.rs"),
                "pub async fn diagnose_start(",
            ),
            (
                "discovery.rs",
                include_str!("discovery.rs"),
                "pub async fn identify_sweep_hosts(",
            ),
        ] {
            let source = crate::source_scan::text(source);
            let from = source
                .find(command)
                .unwrap_or_else(|| panic!("{file} has `{command}`"));
            let body = &source[from..];
            let body = &body[..body.find("\n}\n").unwrap_or(body.len())];
            assert!(
                body.contains("limiter.allow("),
                "{file}: `{command}` starts without being counted"
            );
        }
        let limiter = RateLimiter::default();
        let t0 = Instant::now();
        for job in [Job::GatewayArp, Job::Diagnose, Job::SweepSnmp] {
            assert!(limiter.allow_at(job, t0).is_ok());
            let burst = (0..1000)
                .filter(|_| limiter.allow_at(job, t0).is_err())
                .count();
            assert!(
                burst > 900,
                "a thousand starts in a moment are refused but for the first few"
            );
        }
    }

    #[test]
    fn a_refused_start_is_not_counted() {
        let limiter = RateLimiter::default();
        let t0 = Instant::now();
        for _ in 0..10 {
            limiter.allow_at(Job::Validation, t0).unwrap();
        }
        for s in 1..30 {
            assert!(limiter
                .allow_at(Job::Validation, t0 + Duration::from_secs(s))
                .is_err());
        }
        // Refusals did not push the window: at 60 s all ten slots are free.
        for _ in 0..10 {
            assert!(limiter
                .allow_at(Job::Validation, t0 + Duration::from_secs(60))
                .is_ok());
        }
    }
}
