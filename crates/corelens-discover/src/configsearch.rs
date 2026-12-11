//! Searching every device's newest configuration at once.
//!
//! "Which switches still have `ip http server`", "where is VLAN 30
//! trunked", "who lacks the NTP line": each is a question about the newest
//! backup of every device, and the backups are already on disk. This reads
//! them, one per device, and answers with the device, the line number, the
//! line and the stanza it sits in, and with the devices that have no such
//! line at all.
//!
//! Read-only, and local: it reads the backup folder and nothing else, and
//! never connects to a device.
//!
//! A pattern is either the text exactly as typed or a regular expression,
//! compiled by the `regex` crate with a size limit. That crate matches in
//! time linear in the text, so no pattern can hang on a long configuration;
//! the limit refuses a pattern whose compiled form would be enormous
//! (`(a{1000}){1000}`) before it is built. Each line is matched on its own,
//! so `^` and `$` are the start and end of a line.

use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};

use crate::backup::BackupKind;
use crate::compare::{device_dirs, devices_in, owner_in};

/// Longest pattern accepted. A search, not a program.
pub const MAX_PATTERN: usize = 1_000;
/// Compiled-size ceiling for one pattern.
const REGEX_SIZE: usize = 1 << 20;
/// Most matching lines returned across every device. Each device's count is
/// still the whole count; only the lines listed stop here.
pub const MAX_HITS: usize = 2_000;
/// Largest capture read. A configuration is kilobytes, a big one a few
/// megabytes; anything past this is not a configuration and is named as
/// left out rather than read.
pub const MAX_FILE: u64 = 16 * 1024 * 1024;
/// Longest line returned; a wrapped banner or certificate line can be long.
const MAX_LINE: usize = 300;

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub pattern: String,
    /// A regular expression rather than the text as typed.
    pub regex: bool,
    pub ignore_case: bool,
    /// Running or startup configuration.
    pub kind: BackupKind,
}

/// One line that matched.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// The device as the Backups tab names it.
    pub device: String,
    /// The folder the capture is in, which is what reading it takes.
    pub folder: String,
    pub file: String,
    /// From 1.
    pub line: usize,
    pub text: String,
    /// The stanzas the line sits in, outermost first: `router bgp 65000`,
    /// then ` address-family ipv4`. Empty for a line at the top level.
    pub section: Vec<String>,
}

/// One device searched.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Searched {
    pub device: String,
    pub folder: String,
    /// The newest capture of the kind, which is the one read.
    pub file: String,
    /// The address the capture was taken from, where its name carries one.
    pub address: Option<String>,
    /// Matching lines in it. Zero is the answer to "who does not have it".
    pub count: usize,
}

/// A device whose capture was not read, and why.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub device: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub hits: Vec<Hit>,
    /// Every device whose newest capture of the kind was read, by name.
    pub devices: Vec<Searched>,
    /// Devices with backups but none of this kind. Not "without the
    /// line": nothing about them is known.
    pub no_capture: Vec<String>,
    pub left_out: Vec<LeftOut>,
    /// More lines matched than `MAX_HITS`.
    pub truncated: bool,
}

/// The pattern made ready, or why it cannot be.
pub fn compile(q: &Query) -> Result<Regex, String> {
    if q.pattern.is_empty() {
        return Err("there is nothing to search for".into());
    }
    if q.pattern.len() > MAX_PATTERN {
        return Err(format!(
            "the pattern is longer than {MAX_PATTERN} characters"
        ));
    }
    if !matches!(q.kind, BackupKind::Running | BackupKind::Startup) {
        return Err("only running and startup configurations are searched".into());
    }
    let source = if q.regex {
        q.pattern.clone()
    } else {
        regex::escape(&q.pattern)
    };
    RegexBuilder::new(&source)
        .case_insensitive(q.ignore_case)
        .size_limit(REGEX_SIZE)
        .dfa_size_limit(REGEX_SIZE)
        .build()
        .map_err(|e| {
            // The library's message repeats the pattern with a caret under
            // it, over several lines; the last says what is wrong.
            let text = e.to_string();
            let reason = text
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.trim_start_matches("error: ").to_string())
                .unwrap_or(text);
            format!("the pattern cannot be searched for: {reason}")
        })
}

/// A line that closes a stanza or only separates two, and so is never the
/// heading of the lines after it: IOS's `!`, Junos's `}`, FortiOS's `next`
/// and `end`, and the `exit` forms.
fn closes(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed.starts_with('!')
        || trimmed.starts_with('#')
        || trimmed.starts_with('}')
        || matches!(trimmed, "next" | "end" | "exit" | "quit" | "return")
        || trimmed.starts_with("exit-")
}

fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// Each line of a configuration with the stanzas it sits in, outermost
/// first. A stanza is a line and the lines indented under it, which is how
/// every configuration this reads lays itself out: IOS's `interface`,
/// Junos's braces, FortiOS's `config` and `edit`.
///
/// Calls `each(line number from 1, line, enclosing headings)` for every
/// line that is not blank.
pub fn walk(text: &str, mut each: impl FnMut(usize, &str, &[String])) {
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut headings: Vec<String> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = indent_of(line);
        while stack.last().is_some_and(|(at, _)| *at >= indent) {
            stack.pop();
            headings.pop();
        }
        each(i + 1, line, &headings);
        if !closes(trimmed) {
            stack.push((indent, trimmed.to_string()));
            headings.push(clip(trimmed));
        }
    }
}

fn clip(line: &str) -> String {
    if line.chars().count() > MAX_LINE {
        format!("{}…", line.chars().take(MAX_LINE).collect::<String>())
    } else {
        line.to_string()
    }
}

/// The newest capture of `kind` among a device's captures.
fn newest(caps: &[crate::compare::Capture], kind: BackupKind) -> Option<&PathBuf> {
    caps.iter()
        .filter(|(_, k, _)| *k == kind)
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)))
        .map(|(_, _, p)| p)
}

/// Every device's newest capture of one kind, read: (device, folder, file
/// name, address, text), with the ones that could not be read and those
/// that have no capture of the kind. Shared with the baselines, which
/// judge the same captures.
#[allow(clippy::type_complexity)]
pub fn newest_configs(
    root: &Path,
    kind: BackupKind,
) -> (
    Vec<(String, String, String, Option<String>, String)>,
    Vec<String>,
    Vec<LeftOut>,
) {
    let mut read = Vec::new();
    let mut none = Vec::new();
    let mut left = Vec::new();
    for (folder, dir) in device_dirs(root) {
        for (device, caps) in devices_in(&folder, &dir) {
            if caps.is_empty() {
                continue;
            }
            let Some(path) = newest(&caps, kind) else {
                none.push(device);
                continue;
            };
            let file = path
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if size > MAX_FILE {
                left.push(LeftOut {
                    device,
                    reason: format!(
                        "{file} is {} MB, larger than a configuration",
                        size / (1024 * 1024)
                    ),
                });
                continue;
            }
            match std::fs::read(path) {
                Ok(bytes) => {
                    let owner = owner_in(&file);
                    let address = (!owner.is_empty()).then_some(owner);
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    read.push((device, folder.clone(), file, address, text));
                }
                Err(e) => left.push(LeftOut {
                    device,
                    reason: format!("{file} could not be read: {e}"),
                }),
            }
        }
    }
    (read, none, left)
}

/// Searches every device's newest configuration of the kind asked for.
pub fn search(root: &Path, q: &Query) -> Result<SearchResult, String> {
    let re = compile(q)?;
    let (configs, no_capture, left_out) = newest_configs(root, q.kind);
    let mut out = SearchResult {
        no_capture,
        left_out,
        ..SearchResult::default()
    };
    for (device, folder, file, address, text) in configs {
        let mut count = 0;
        walk(&text, |n, line, section| {
            if !re.is_match(line) {
                return;
            }
            count += 1;
            if out.hits.len() >= MAX_HITS {
                out.truncated = true;
                return;
            }
            out.hits.push(Hit {
                device: device.clone(),
                folder: folder.clone(),
                file: file.clone(),
                line: n,
                text: clip(line),
                section: section.to_vec(),
            });
        });
        out.devices.push(Searched {
            device,
            folder,
            file,
            address,
            count,
        });
    }
    out.devices.sort_by(|a, b| a.device.cmp(&b.device));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::write_capture;

    fn temp_root(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "corelens-configsearch-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const OLD: &str = "20260828-090000";
    const NEW: &str = "20260829-090000";

    // Made up for the tests: documentation names and addresses only.
    const SW_A: &str = "hostname EXAMPLE-SW-A\n!\nip http server\n!\nntp server 192.0.2.123\n!\ninterface GigabitEthernet1/0/1\n description uplink\n switchport mode trunk\n switchport trunk allowed vlan 10,30\n!\nrouter bgp 64500\n address-family ipv4\n  neighbor 198.51.100.1 activate\n exit-address-family\n!\nend\n";
    const SW_B: &str = "hostname EXAMPLE-SW-B\n!\nno ip http server\n!\ninterface GigabitEthernet1/0/2\n switchport mode access\n switchport access vlan 30\n!\nend\n";
    const SW_B_OLD: &str = "hostname EXAMPLE-SW-B\n!\nip http server\nntp server 192.0.2.123\n!\ninterface GigabitEthernet1/0/2\n!\nend\n";

    /// A folder of captures of its own for each test: tests run side by side.
    fn lab(label: &str) -> PathBuf {
        let root = temp_root(label);
        write_capture(
            &root,
            "EXAMPLE-SW-A",
            "192.0.2.11",
            NEW,
            BackupKind::Running,
            SW_A,
        )
        .unwrap();
        write_capture(
            &root,
            "EXAMPLE-SW-B",
            "192.0.2.12",
            OLD,
            BackupKind::Running,
            SW_B_OLD,
        )
        .unwrap();
        write_capture(
            &root,
            "EXAMPLE-SW-B",
            "192.0.2.12",
            NEW,
            BackupKind::Running,
            SW_B,
        )
        .unwrap();
        // A device with only a startup configuration.
        write_capture(
            &root,
            "EXAMPLE-SW-C",
            "192.0.2.13",
            NEW,
            BackupKind::Startup,
            SW_B,
        )
        .unwrap();
        root
    }

    fn q(pattern: &str, regex: bool) -> Query {
        Query {
            pattern: pattern.into(),
            regex,
            ignore_case: false,
            kind: BackupKind::Running,
        }
    }

    #[test]
    fn a_literal_finds_the_line_in_the_newest_capture_only() {
        let root = lab("lab1");
        let r = search(&root, &q("ntp server", false)).unwrap();
        // SW-B's older capture has the line; its newest does not.
        assert_eq!(r.hits.len(), 1, "{:?}", r.hits);
        let hit = &r.hits[0];
        assert_eq!(hit.device, "EXAMPLE-SW-A");
        assert_eq!(hit.folder, "EXAMPLE-SW-A");
        assert_eq!(hit.line, 5);
        assert_eq!(hit.text, "ntp server 192.0.2.123");
        assert!(hit.section.is_empty());
        assert!(hit.file.contains(NEW) && hit.file.contains("running-config"));
    }

    #[test]
    fn the_devices_without_the_line_are_listed() {
        let root = lab("lab2");
        let r = search(&root, &q("ntp server", false)).unwrap();
        let missing: Vec<&str> = r
            .devices
            .iter()
            .filter(|d| d.count == 0)
            .map(|d| d.device.as_str())
            .collect();
        assert_eq!(missing, ["EXAMPLE-SW-B"]);
        assert_eq!(r.devices.len(), 2);
        assert_eq!(r.devices[1].address.as_deref(), Some("192.0.2.12"));
        // The startup-only device is neither a hit nor a miss.
        assert_eq!(r.no_capture, ["EXAMPLE-SW-C"]);
    }

    #[test]
    fn a_literal_is_not_read_as_a_pattern() {
        let root = lab("lab3");
        // `.` would match any character as a regular expression.
        let r = search(&root, &q("vlan 10.30", false)).unwrap();
        assert!(r.hits.is_empty());
        let r = search(&root, &q("vlan 10.30", true)).unwrap();
        assert_eq!(r.hits.len(), 1);
    }

    #[test]
    fn a_regex_is_anchored_per_line_and_names_the_stanza() {
        let root = lab("lab4");
        let r = search(&root, &q(r"^ switchport .*vlan.*\b30\b", true)).unwrap();
        let found: Vec<(&str, usize, &[String])> = r
            .hits
            .iter()
            .map(|h| (h.device.as_str(), h.line, h.section.as_slice()))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "EXAMPLE-SW-A",
                    10,
                    &["interface GigabitEthernet1/0/1".to_string()][..]
                ),
                (
                    "EXAMPLE-SW-B",
                    7,
                    &["interface GigabitEthernet1/0/2".to_string()][..]
                ),
            ]
        );
        // `^ip http server` is not `no ip http server`.
        let r = search(&root, &q("^ip http server$", true)).unwrap();
        assert_eq!(r.hits.len(), 1);
        assert_eq!(r.hits[0].device, "EXAMPLE-SW-A");
    }

    #[test]
    fn a_nested_line_names_every_stanza_it_is_in() {
        let root = lab("lab5");
        let r = search(&root, &q("neighbor 198.51.100.1", false)).unwrap();
        assert_eq!(r.hits.len(), 1);
        assert_eq!(
            r.hits[0].section,
            ["router bgp 64500", "address-family ipv4"]
        );
        // A line after the stanza closed is at the top again.
        let r = search(&root, &q("end", false)).unwrap();
        assert!(r.hits.iter().all(|h| h.section.is_empty()), "{:?}", r.hits);
    }

    #[test]
    fn case_is_ignored_when_asked() {
        let root = lab("lab6");
        let mut query = q("HOSTNAME example-sw-a", false);
        assert!(search(&root, &query).unwrap().hits.is_empty());
        query.ignore_case = true;
        assert_eq!(search(&root, &query).unwrap().hits.len(), 1);
    }

    #[test]
    fn startup_configurations_are_searched_on_their_own() {
        let root = lab("lab7");
        let mut query = q("switchport access vlan 30", false);
        query.kind = BackupKind::Startup;
        let r = search(&root, &query).unwrap();
        assert_eq!(r.hits.len(), 1);
        assert_eq!(r.hits[0].device, "EXAMPLE-SW-C");
        assert_eq!(r.no_capture, ["EXAMPLE-SW-A", "EXAMPLE-SW-B"]);
        query.kind = BackupKind::ShowCommands;
        assert!(search(&root, &query).is_err());
    }

    #[test]
    fn a_pattern_too_big_to_build_is_refused_not_run() {
        let root = lab("lab8");
        let err = search(&root, &q("(a{1000}){1000}", true)).unwrap_err();
        assert!(err.contains("cannot be searched"), "{err}");
        let err = search(&root, &q("(unclosed", true)).unwrap_err();
        assert!(err.contains("cannot be searched"), "{err}");
        assert!(!err.contains('\n'), "one line: {err}");
        assert!(search(&root, &q("", false)).is_err());
        assert!(search(&root, &q(&"x".repeat(MAX_PATTERN + 1), false)).is_err());
    }

    #[test]
    fn the_lines_listed_stop_at_the_limit_but_the_counts_do_not() {
        let root = temp_root("many");
        let mut config = String::from("hostname EXAMPLE-SW-D\n");
        for i in 0..(MAX_HITS + 10) {
            config.push_str(&format!("vlan {i}\n"));
        }
        write_capture(
            &root,
            "EXAMPLE-SW-D",
            "192.0.2.14",
            NEW,
            BackupKind::Running,
            &config,
        )
        .unwrap();
        let r = search(&root, &q("vlan ", false)).unwrap();
        assert_eq!(r.hits.len(), MAX_HITS);
        assert!(r.truncated);
        assert_eq!(r.devices[0].count, MAX_HITS + 10);
    }

    #[test]
    fn junos_and_fortios_stanzas_are_followed_by_indentation() {
        let junos = "system {\n    host-name EXAMPLE-FW;\n    ntp {\n        server 192.0.2.123;\n    }\n}\ninterfaces {\n    ge-0/0/0 {\n        unit 0;\n    }\n}\n";
        let mut seen = Vec::new();
        walk(junos, |n, line, section| {
            if line.contains("server") || line.contains("unit") {
                seen.push((n, section.to_vec()));
            }
        });
        assert_eq!(
            seen,
            [
                (4, vec!["system {".to_string(), "ntp {".to_string()]),
                (
                    9,
                    vec!["interfaces {".to_string(), "ge-0/0/0 {".to_string()]
                ),
            ]
        );
        let forti = "config system interface\n    edit \"port1\"\n        set ip 192.0.2.1 255.255.255.0\n    next\n    edit \"port2\"\n        set status down\n    next\nend\n";
        let mut seen = Vec::new();
        walk(forti, |_, line, section| {
            if line.trim_start().starts_with("set ") {
                seen.push(section.to_vec());
            }
        });
        assert_eq!(
            seen,
            [
                vec![
                    "config system interface".to_string(),
                    "edit \"port1\"".to_string()
                ],
                vec![
                    "config system interface".to_string(),
                    "edit \"port2\"".to_string()
                ],
            ]
        );
    }
}
