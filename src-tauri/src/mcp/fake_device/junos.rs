use super::*;

pub(super) const JUNOS_VERSION: &str = "Hostname: SW1\r\nModel: ex2300-24t\r\nJunos: 22.4R1.10\r\nJUNOS OS Kernel 64-bit  [20221220.0b7d1a1_builder_stable_12]\r\n";

/// `show system commit`, newest first, each entry's time a minute after
/// the one before it. An entry made with `commit confirmed` keeps that
/// note after it has been confirmed or rolled back, as the device's own
/// history does: only the newest entry says whether a timer is waiting.
/// While a confirm is waiting, the newest entry gives the minutes it has
/// left, rounded up; every other entry the minutes it was given.
pub(super) fn junos_commit_log(commits: &[Commit], left: Option<Duration>) -> String {
    let mut out = String::new();
    let newest = commits.len().checked_sub(1);
    for (n, e) in commits.iter().enumerate().rev() {
        let at = format!("2026-12-03 14:{:02}:00 UTC", 30 + n);
        let minutes = match left {
            Some(left) if Some(n) == newest => left.as_secs().div_ceil(60),
            _ => e.minutes,
        };
        let note = if e.confirmed {
            format!(" commit confirmed, rollback in {minutes}mins")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "{}   {at} by {} via {}{note}\r\n",
            commits.len() - 1 - n,
            e.user,
            e.via
        ));
        if let Some(comment) = &e.comment {
            out.push_str(&format!("    {comment}\r\n"));
        }
    }
    out
}

pub(super) fn junos_running() -> Vec<String> {
    [
        "set system host-name SW1",
        "set interfaces ge-0/0/1 description uplink",
        "set interfaces ge-0/0/5 description spare",
        "set interfaces irb unit 10 family inet address 192.0.2.10/24",
        "set routing-options static route 0.0.0.0/0 next-hop 192.0.2.1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// What Junos's `show | compare` prints for a candidate against the active
/// configuration: each statement that differs under the `[edit …]` line of
/// the hierarchy it is in, `-` for what the candidate takes out and `+` for
/// what it puts in, as Juniper's examples show it. The fake keeps its
/// configuration as `set` lines, so a statement is its last two words and
/// the hierarchy the words before them.
pub(super) fn junos_compare(active: &[String], candidate: &[String]) -> String {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let removed = active
        .iter()
        .filter(|l| !candidate.contains(l))
        .map(|l| ('-', l));
    let added = candidate
        .iter()
        .filter(|l| !active.contains(l))
        .map(|l| ('+', l));
    for (mark, line) in removed.chain(added) {
        let words: Vec<&str> = line.trim_start_matches("set ").split_whitespace().collect();
        let cut = words.len().saturating_sub(2);
        let path = words[..cut].join(" ");
        let statement = format!("{mark}    {};", words[cut..].join(" "));
        match groups.iter_mut().find(|(p, _)| *p == path) {
            Some((_, lines)) => lines.push(statement),
            None => groups.push((path, vec![statement])),
        }
    }
    let mut out = String::new();
    for (path, lines) in groups {
        out.push_str(&if path.is_empty() {
            "[edit]\r\n".to_string()
        } else {
            format!("[edit {path}]\r\n")
        });
        for l in lines {
            out.push_str(&format!("{l}\r\n"));
        }
    }
    out
}
