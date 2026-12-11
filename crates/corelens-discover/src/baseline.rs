//! Golden configurations: what a group of devices' configuration should be,
//! and each device's newest configuration judged against it.
//!
//! A baseline is an approved configuration (a backup promoted, or text
//! pasted) attached to a group of devices: all of them, a site, a role, a
//! vendor, a tag or one device. Judging a device's configuration against it
//! gives the lines the baseline has and the device lacks (*missing*) and
//! the lines the device has and the baseline does not (*extra*). Nothing is
//! sent to a device; putting a device right is the engineer's.
//!
//! **Lines are compared within their stanza.** ` shutdown` under one
//! interface is not ` shutdown` under another, so each line is compared
//! with the stanzas it sits in, found by indentation as the search finds
//! them. Order within a stanza does not matter: devices print some lists in
//! an order of their own.
//!
//! **Variables.** A baseline for many devices cannot carry each one's
//! hostname or address. `{{name}}` in a baseline line stands for any one
//! word (a run of characters without a space): `hostname {{host}}`,
//! ` ip address {{ip}} 255.255.255.0`. The name is for the reader only.
//!
//! **Ignored lines.** Every comment line (starting `!`, `#` or `:`), the
//! lines a device writes anew at every read (`capture::rewritten_on_read`,
//! and IOS's `Building configuration...` and `Current configuration :`),
//! and any line matching one of the baseline's own ignore patterns. A
//! pattern that matches a stanza's heading ignores the whole stanza:
//! `^interface GigabitEthernet1/0/` sets every access port aside.
//!
//! Secrets are not compared as values: the caller scrubs both sides with
//! the same scrub as the kept collection replies before judging, so a
//! baseline never holds a device's secret and a result never shows one.

use std::collections::HashMap;

use regex::{Regex, RegexBuilder};

use crate::configsearch::walk;

/// Most ignore patterns one baseline keeps.
pub const MAX_IGNORE: usize = 100;
/// Longest ignore pattern.
pub const MAX_PATTERN: usize = 1_000;
/// Compiled-size ceiling for one pattern.
const REGEX_SIZE: usize = 1 << 20;
/// Most missing or extra lines listed; the counts are always whole.
pub const MAX_LINES: usize = 500;
/// Largest baseline kept, in bytes of text.
pub const MAX_TEXT: usize = 2 * 1024 * 1024;

/// Which devices a baseline is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupKind {
    All,
    Site,
    Role,
    Vendor,
    Tag,
    Device,
}

impl GroupKind {
    pub fn slug(&self) -> &'static str {
        match self {
            GroupKind::All => "all",
            GroupKind::Site => "site",
            GroupKind::Role => "role",
            GroupKind::Vendor => "vendor",
            GroupKind::Tag => "tag",
            GroupKind::Device => "device",
        }
    }

    pub fn from_slug(s: &str) -> Option<GroupKind> {
        [
            GroupKind::All,
            GroupKind::Site,
            GroupKind::Role,
            GroupKind::Vendor,
            GroupKind::Tag,
            GroupKind::Device,
        ]
        .into_iter()
        .find(|k| k.slug() == s)
    }
}

/// What the diagram says of one device, as a group is matched against.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceKeys {
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether a baseline's group takes in a device. `name` and `address` are
/// the device's as its backup has them; `keys` what the diagram says of
/// it, where it is drawn. A group by site, role, vendor or tag takes in
/// only a device the diagram describes; a device not drawn is judged only
/// by a baseline for every device or for it by name.
pub fn applies(
    kind: GroupKind,
    value: &str,
    name: &str,
    address: Option<&str>,
    keys: Option<&DeviceKeys>,
) -> bool {
    let value = value.trim();
    match kind {
        GroupKind::All => true,
        GroupKind::Device => {
            !value.is_empty() && (same(value, name) || address.is_some_and(|a| a == value))
        }
        GroupKind::Site => !value.is_empty() && keys.is_some_and(|k| same(&k.site, value)),
        GroupKind::Role => !value.is_empty() && keys.is_some_and(|k| same(&k.role, value)),
        GroupKind::Vendor => !value.is_empty() && keys.is_some_and(|k| same(&k.vendor, value)),
        GroupKind::Tag => {
            !value.is_empty() && keys.is_some_and(|k| k.tags.iter().any(|t| same(t, value)))
        }
    }
}

/// What the diagram says of a backed-up device. The page sends its devices
/// keyed by what each is drawn as and by each of its addresses; a backup is
/// filed under what the device calls itself. So its folder's name is tried,
/// then its address, then a drawn name that makes the same folder name.
pub fn keys_of<'a>(
    name: &str,
    address: Option<&str>,
    drawn: &'a HashMap<String, DeviceKeys>,
) -> Option<&'a DeviceKeys> {
    if let Some(k) = drawn.get(name) {
        return Some(k);
    }
    if let Some(k) = address.and_then(|a| drawn.get(a)) {
        return Some(k);
    }
    drawn
        .iter()
        .filter(|(label, _)| {
            crate::backup::safe_component(label).is_some_and(|f| f.eq_ignore_ascii_case(name))
        })
        .min_by(|a, b| a.0.cmp(b.0))
        .map(|(_, k)| k)
}

/// The ignore patterns made ready, or why one cannot be.
pub fn compile_ignore(patterns: &[String]) -> Result<Vec<Regex>, String> {
    if patterns.len() > MAX_IGNORE {
        return Err(format!(
            "a golden configuration keeps at most {MAX_IGNORE} ignore patterns"
        ));
    }
    patterns
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| {
            if p.len() > MAX_PATTERN {
                return Err(format!(
                    "an ignore pattern is longer than {MAX_PATTERN} characters"
                ));
            }
            RegexBuilder::new(p)
                .size_limit(REGEX_SIZE)
                .dfa_size_limit(REGEX_SIZE)
                .build()
                .map_err(|e| {
                    let text = e.to_string();
                    let reason = text
                        .lines()
                        .rev()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .map(|l| l.trim_start_matches("error: ").to_string())
                        .unwrap_or(text);
                    format!("the ignore pattern `{p}` cannot be used: {reason}")
                })
        })
        .collect()
}

/// A line that is never configuration, or that the device rewrites by itself.
fn volatile(trimmed: &str) -> bool {
    trimmed.starts_with('!')
        || trimmed.starts_with('#')
        || trimmed.starts_with(':')
        || trimmed.starts_with("Building configuration")
        || trimmed.starts_with("Current configuration :")
        || crate::capture::rewritten_on_read(trimmed)
}

/// One line of a baseline or a configuration that the other lacks.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// From 1, in the text it is from (the baseline for a missing line,
    /// the device's configuration for an extra one).
    pub line: usize,
    pub text: String,
    /// The stanzas it sits in, outermost first.
    pub section: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Judged {
    pub missing: Vec<Line>,
    pub extra: Vec<Line>,
    pub missing_count: usize,
    pub extra_count: usize,
    /// Lines of the device's configuration set aside: comments, the lines
    /// a device rewrites, and those an ignore pattern took.
    pub ignored: usize,
    /// More lines differ than are listed.
    pub truncated: bool,
}

/// One element of a baseline line's place: the text as written, or, with a
/// `{{variable}}` in it, a pattern.
enum Part {
    Text(String),
    Pattern(Regex),
}

impl Part {
    fn of(text: &str) -> Part {
        if !text.contains("{{") {
            return Part::Text(text.to_string());
        }
        let mut source = String::from("^");
        let mut rest = text;
        while let Some(open) = rest.find("{{") {
            let Some(close) = rest[open + 2..].find("}}") else {
                break;
            };
            source.push_str(&regex::escape(&rest[..open]));
            source.push_str(r"\S+");
            rest = &rest[open + 2 + close + 2..];
        }
        source.push_str(&regex::escape(rest));
        source.push('$');
        match Regex::new(&source) {
            Ok(re) => Part::Pattern(re),
            Err(_) => Part::Text(text.to_string()),
        }
    }

    fn matches(&self, text: &str) -> bool {
        match self {
            Part::Text(t) => t == text,
            Part::Pattern(re) => re.is_match(text),
        }
    }
}

struct Entry {
    line: usize,
    /// The headings, then the line itself, each trimmed.
    path: Vec<String>,
    shown_section: Vec<String>,
}

/// The lines worth comparing, each with its place, and how many were set
/// aside.
fn entries(text: &str, ignore: &[Regex]) -> (Vec<Entry>, usize) {
    let mut out = Vec::new();
    let mut ignored = 0;
    walk(text, |n, line, section| {
        let trimmed = line.trim();
        if volatile(trimmed)
            || ignore
                .iter()
                .any(|re| re.is_match(trimmed) || section.iter().any(|h| re.is_match(h)))
        {
            ignored += 1;
            return;
        }
        let mut path: Vec<String> = section.to_vec();
        path.push(trimmed.to_string());
        out.push(Entry {
            line: n,
            path,
            shown_section: section.to_vec(),
        });
    });
    (out, ignored)
}

fn listed(e: &Entry) -> Line {
    let text = e.path.last().cloned().unwrap_or_default();
    Line {
        line: e.line,
        text: if text.chars().count() > 300 {
            format!("{}…", text.chars().take(300).collect::<String>())
        } else {
            text
        },
        section: e.shown_section.clone(),
    }
}

/// One configuration against one baseline.
pub fn judge(baseline: &str, ignore: &[Regex], config: &str) -> Judged {
    let (wanted, _) = entries(baseline, ignore);
    let (have, ignored) = entries(config, ignore);

    // The device's lines by their place, for the baseline lines written out
    // in full; each is used once.
    let mut by_path: HashMap<&[String], Vec<usize>> = HashMap::new();
    for (i, e) in have.iter().enumerate().rev() {
        by_path.entry(e.path.as_slice()).or_default().push(i);
    }
    let mut used = vec![false; have.len()];
    let mut missing: Vec<&Entry> = Vec::new();
    let mut with_variables: Vec<(&Entry, Vec<Part>)> = Vec::new();
    for w in &wanted {
        if w.path.iter().any(|p| p.contains("{{")) {
            with_variables.push((w, w.path.iter().map(|p| Part::of(p)).collect()));
            continue;
        }
        match by_path.get_mut(w.path.as_slice()).and_then(Vec::pop) {
            Some(i) => used[i] = true,
            None => missing.push(w),
        }
    }
    // Lines with a variable after those without, so a variable does not
    // take a line a line written out in full was waiting for.
    for (w, parts) in with_variables {
        let found = have.iter().enumerate().position(|(i, h)| {
            !used[i]
                && h.path.len() == parts.len()
                && parts.iter().zip(&h.path).all(|(p, t)| p.matches(t))
        });
        match found {
            Some(i) => used[i] = true,
            None => missing.push(w),
        }
    }
    missing.sort_by_key(|e| e.line);
    let extra: Vec<&Entry> = have
        .iter()
        .enumerate()
        .filter(|(i, _)| !used[*i])
        .map(|(_, e)| e)
        .collect();
    Judged {
        missing_count: missing.len(),
        extra_count: extra.len(),
        truncated: missing.len() > MAX_LINES || extra.len() > MAX_LINES,
        missing: missing.into_iter().take(MAX_LINES).map(listed).collect(),
        extra: extra.into_iter().take(MAX_LINES).map(listed).collect(),
        ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made up for the tests: documentation names and addresses, and no
    // secret of any kind.
    const GOLDEN: &str = "hostname {{host}}\n!\nservice timestamps log datetime msec\nno ip http server\nntp server 192.0.2.123\n!\ninterface Vlan10\n ip address {{ip}} 255.255.255.0\n no shutdown\n!\nline vty 0 4\n transport input ssh\n!\nend\n";

    const GOOD: &str = "Building configuration...\n\nCurrent configuration : 512 bytes\n!\n! Last configuration change at 10:00:00 UTC Mon Aug 31 2026\n!\nhostname EXAMPLE-SW-A\n!\nservice timestamps log datetime msec\nno ip http server\nntp server 192.0.2.123\nntp clock-period 36028797\n!\ninterface Vlan10\n no shutdown\n ip address 192.0.2.11 255.255.255.0\n!\nline vty 0 4\n transport input ssh\n!\nend\n";

    fn ignore(p: &[&str]) -> Vec<Regex> {
        compile_ignore(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn a_device_as_the_baseline_has_it_matches_whatever_its_comments_and_order() {
        let j = judge(GOLDEN, &[], GOOD);
        assert_eq!(j.missing, [], "{j:?}");
        assert_eq!(j.extra, [], "{j:?}");
        assert_eq!((j.missing_count, j.extra_count), (0, 0));
        // The banner lines, the comments and the clock correction.
        assert!(j.ignored >= 5, "{}", j.ignored);
    }

    #[test]
    fn a_missing_line_is_named_with_its_stanza_and_its_line_in_the_baseline() {
        let config = GOOD.replace(" transport input ssh\n", " transport input telnet ssh\n");
        let j = judge(GOLDEN, &[], &config);
        assert_eq!(texts(&j.missing), ["transport input ssh"]);
        assert_eq!(j.missing[0].section, ["line vty 0 4"]);
        assert_eq!(j.missing[0].line, 12);
        assert_eq!(texts(&j.extra), ["transport input telnet ssh"]);
        assert_eq!(j.extra[0].section, ["line vty 0 4"]);
    }

    #[test]
    fn an_extra_line_is_named_and_a_line_is_compared_only_within_its_stanza() {
        let config = GOOD.replace("no ip http server\n", "ip http server\n")
            + "interface Vlan20\n no shutdown\n!\n";
        let j = judge(GOLDEN, &[], &config);
        assert_eq!(texts(&j.missing), ["no ip http server"]);
        assert!(j.missing[0].section.is_empty());
        // ` no shutdown` under Vlan20 is not the one under Vlan10.
        assert_eq!(
            texts(&j.extra),
            ["ip http server", "interface Vlan20", "no shutdown"]
        );
        assert_eq!(j.extra[2].section, ["interface Vlan20"]);
    }

    #[test]
    fn a_variable_stands_for_one_word_and_nothing_more() {
        let config = GOOD.replace(
            " ip address 192.0.2.11 255.255.255.0",
            " ip address 192.0.2.11 255.255.255.128",
        );
        let j = judge(GOLDEN, &[], &config);
        assert_eq!(texts(&j.missing), ["ip address {{ip}} 255.255.255.0"]);
        assert_eq!(texts(&j.extra), ["ip address 192.0.2.11 255.255.255.128"]);
        // A variable is a word: two words do not fill it.
        let two = GOOD.replace("hostname EXAMPLE-SW-A", "hostname EXAMPLE SW");
        assert_eq!(
            texts(&judge(GOLDEN, &[], &two).missing),
            ["hostname {{host}}"]
        );
    }

    #[test]
    fn an_ignore_pattern_sets_a_line_aside_and_on_a_heading_its_whole_stanza() {
        let config = GOOD.to_string()
            + "interface GigabitEthernet1/0/1\n description desk 12\n switchport access vlan 10\n!\nsnmp-server location EXAMPLE-ROOM-1\n";
        let j = judge(GOLDEN, &[], &config);
        // The port, its two lines, and the location.
        assert_eq!(j.extra_count, 4, "{j:?}");
        let j = judge(
            GOLDEN,
            &ignore(&["^interface GigabitEthernet1/0/", "^snmp-server location "]),
            &config,
        );
        assert_eq!((j.missing_count, j.extra_count), (0, 0), "{j:?}");
    }

    #[test]
    fn volatile_lines_are_never_a_difference() {
        // NX-OS's read time and an older IOS's clock correction.
        let a = format!("!Time: Mon Aug 31 10:00:00 2026\n{GOOD}");
        let j = judge(
            GOLDEN,
            &[],
            &a.replace("ntp clock-period 36028797", "ntp clock-period 17179869"),
        );
        assert_eq!((j.missing_count, j.extra_count), (0, 0), "{j:?}");
    }

    #[test]
    fn a_line_the_baseline_lists_twice_needs_two() {
        let golden = "logging host 192.0.2.50\nlogging host 192.0.2.50\n";
        let j = judge(golden, &[], "logging host 192.0.2.50\n");
        assert_eq!(j.missing_count, 1);
    }

    #[test]
    fn the_lists_stop_at_the_limit_and_the_counts_do_not() {
        let config: String = (0..MAX_LINES + 7).map(|i| format!("vlan {i}\n")).collect();
        let j = judge("hostname EXAMPLE\n", &[], &config);
        assert_eq!(j.extra.len(), MAX_LINES);
        assert_eq!(j.extra_count, MAX_LINES + 7);
        assert_eq!(j.missing_count, 1);
        assert!(j.truncated);
    }

    #[test]
    fn an_ignore_pattern_that_cannot_be_used_is_refused_by_name() {
        let err = compile_ignore(&["(a{1000}){1000}".to_string()]).unwrap_err();
        assert!(err.contains("cannot be used"), "{err}");
        let err = compile_ignore(&["(open".to_string()]).unwrap_err();
        assert!(err.contains("`(open`") && !err.contains('\n'), "{err}");
        let many: Vec<String> = (0..=MAX_IGNORE).map(|i| format!("x{i}")).collect();
        assert!(compile_ignore(&many).is_err());
        // Blank lines in the list are not patterns.
        assert_eq!(
            compile_ignore(&[" ".to_string(), "a".to_string()])
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn a_group_takes_in_the_devices_the_diagram_describes() {
        let keys = DeviceKeys {
            site: "Example Site".into(),
            role: "Access".into(),
            vendor: "Cisco".into(),
            tags: vec!["floor-2".into()],
        };
        let k = Some(&keys);
        let ip = Some("192.0.2.11");
        assert!(applies(GroupKind::All, "", "SW", None, None));
        assert!(applies(GroupKind::Site, "example site", "SW", ip, k));
        assert!(applies(GroupKind::Role, " access ", "SW", ip, k));
        assert!(applies(GroupKind::Vendor, "CISCO", "SW", ip, k));
        assert!(applies(GroupKind::Tag, "Floor-2", "SW", ip, k));
        assert!(!applies(GroupKind::Tag, "floor-3", "SW", ip, k));
        assert!(!applies(GroupKind::Role, "core", "SW", ip, k));
        // Not drawn: only by name or for every device.
        assert!(!applies(GroupKind::Site, "Example Site", "SW", ip, None));
        assert!(applies(GroupKind::Device, "sw", "SW", ip, None));
        assert!(applies(GroupKind::Device, "192.0.2.11", "SW", ip, None));
        // An empty value takes in nothing.
        assert!(!applies(
            GroupKind::Site,
            " ",
            "SW",
            ip,
            Some(&DeviceKeys::default())
        ));
    }

    #[test]
    fn a_backed_up_device_is_found_on_the_diagram_by_name_address_or_folder() {
        let mut drawn = HashMap::new();
        let a = DeviceKeys {
            role: "Access".into(),
            ..DeviceKeys::default()
        };
        let b = DeviceKeys {
            role: "Core".into(),
            ..DeviceKeys::default()
        };
        drawn.insert("EXAMPLE-SW-A".to_string(), a.clone());
        drawn.insert("192.0.2.12".to_string(), b.clone());
        drawn.insert("Core switch 1".to_string(), b.clone());
        assert_eq!(keys_of("EXAMPLE-SW-A", None, &drawn), Some(&a));
        assert_eq!(
            keys_of("EXAMPLE-SW-B", Some("192.0.2.12"), &drawn),
            Some(&b)
        );
        assert_eq!(keys_of("core-switch-1", None, &drawn), Some(&b));
        assert_eq!(keys_of("EXAMPLE-SW-Z", Some("192.0.2.99"), &drawn), None);
    }
}
