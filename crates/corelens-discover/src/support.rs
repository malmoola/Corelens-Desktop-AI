//! A support capture: what a device answered, written down so a parser can be
//! corrected against it.
//!
//! Every dialect built from documentation is a hypothesis until a real device
//! has answered, and the operator's own kit is where those answers come from.
//! Keeps device output out of the debug log, and stays: this is a
//! different file, asked for by a tick on the crawl, holding **only the replies
//! to the crawl's identity commands** — never a configuration — after a
//! redaction pass, and written to a folder of its own.
//!
//! What the redaction knows: every secret the run was given (the SSH
//! password, the enable password, the fallback passwords, the SNMP
//! communities and passphrases), replaced wherever they occur; and any line
//! that names a password, secret, community, key or passphrase, whose value
//! is dropped whatever it is. A test below runs a known password through it
//! and asserts it never reaches the file.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use regex::Regex;

/// Where the replies go, and what must never be in them.
#[derive(Debug)]
pub struct SupportCapture {
    dir: PathBuf,
    secrets: Vec<String>,
    written: AtomicUsize,
    /// The first problem writing, kept so the summary can say it.
    problem: Mutex<Option<String>>,
}

/// What a crawl reports about its capture afterwards.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub folder: String,
    pub files: usize,
    pub problem: Option<String>,
}

impl SupportCapture {
    /// Creates the folder now, so a folder that cannot be made is reported
    /// before anybody waits for a file that never appears.
    pub fn open(dir: PathBuf, secrets: Vec<String>) -> Result<Self, String> {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        Ok(Self {
            dir,
            secrets: secrets.into_iter().filter(|s| !s.is_empty()).collect(),
            written: AtomicUsize::new(0),
            problem: Mutex::new(None),
        })
    }

    /// Writes one reply as `<dir>/<host>/<n>-<command>.txt` and says where,
    /// relative to the folder, so the debug log can name it. A
    /// command that reads a configuration is skipped, whatever it answered.
    pub fn record(&self, host: &str, command: &str, output: &str) -> Option<String> {
        if is_configuration(command) {
            return None;
        }
        let n = self.written.fetch_add(1, Ordering::SeqCst) + 1;
        let folder = self.dir.join(component(host));
        let name = format!("{n:03}-{}.txt", component(command));
        let path = folder.join(&name);
        let body = format!(
            "# Corelens support capture\n# host: {host}\n# command: {command}\n# lines: {}\n\n{}\n",
            output.lines().count(),
            redact(output, &self.secrets)
        );
        let result = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, body));
        owner_only(&path);
        if let Err(e) = result {
            if let Ok(mut p) = self.problem.lock() {
                p.get_or_insert_with(|| format!("could not write {}: {e}", path.display()));
            }
            return None;
        }
        Some(format!("{}/{name}", component(host)))
    }

    pub fn summary(&self) -> Summary {
        Summary {
            folder: self.dir.display().to_string(),
            files: self.written.load(Ordering::SeqCst),
            problem: self.problem.lock().ok().and_then(|p| p.clone()),
        }
    }
}

/// A command whose reply is a configuration, on any platform this reads:
/// Cisco's `show running-config`, FortiOS's `show full-configuration` and
/// its bare `show` inside a table, Junos's `show configuration`, MikroTik's
/// `export`, PAN-OS's `show config`.
pub fn is_configuration(command: &str) -> bool {
    let c = command.trim().to_ascii_lowercase();
    c.contains("config")
        || c == "show"
        || c.starts_with("show full")
        || c.starts_with("export")
        || c.starts_with("/export")
        || c.contains("running")
        || c.contains("startup")
}

/// A folder or file name from a host or a command: letters, digits, dots and
/// dashes, and nothing that could leave the folder.
fn component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(80));
    let mut dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
        if out.len() >= 80 {
            break;
        }
    }
    let out = out.trim_matches(['-', '.']).to_string();
    if out.is_empty() {
        "unnamed".into()
    } else {
        out
    }
}

const SENSITIVE: [&str; 7] = [
    "password",
    "passwd",
    "secret",
    "community",
    "passphrase",
    "auth-key",
    "authentication-key",
];

/// One of the application's own sentences with every known secret
/// replaced and nothing else touched.
///
/// [`redact`] is for what a device said: a line of a configuration that
/// names a password is cut whatever follows the word. A sentence the
/// application wrote names a community or a password to explain something
/// ("check the community or v3 user") and holds no value to cut, so it
/// stays whole. The longest secret is replaced first, so one that
/// contains another leaves no part behind.
pub fn own_words(text: &str, secrets: &[String]) -> String {
    let mut known: Vec<&str> = secrets
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    known.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mut out = text.to_string();
    for secret in known {
        out = out.replace(secret, "[redacted]");
    }
    out
}

/// What stands where a known secret was in what [`redact`] returns.
pub const KNOWN: &str = "[redacted]";

/// What a line that names a secret ends in once its value was dropped.
pub const DROPPED: &str = "[value removed]";

/// What a device said, with every known secret replaced, and the value of
/// every line that names one dropped, and the live keys of a FortiGate's
/// IPsec SAs removed. For device output only: an application's own
/// sentence goes through [`own_words`].
pub fn redact(output: &str, secrets: &[String]) -> String {
    redact_but(output, secrets, |_| false)
}

/// [`redact`] for a reply that has been through the scrub, which knows a
/// secret by its keyword and has marked where each one stood. A line whose
/// secret is marked is left as it is, and so is one that only sounds as if
/// it held one (`service password-encryption`): what is kept of a
/// configuration then still says which user, which community's access list
/// and which neighbour a line is about.
pub fn redact_scrubbed(output: &str, secrets: &[String]) -> String {
    redact_but(output, secrets, |l| holds_no_value(l) || is_marked(l))
}

fn redact_but(output: &str, secrets: &[String], leave: fn(&str) -> bool) -> String {
    let output = crate::fortigate_ipsec::mask_sa_keys(output);
    let mut out = String::with_capacity(output.len());
    for line in output.lines() {
        let mut l = line.to_string();
        for s in secrets {
            if !s.is_empty() {
                l = l.replace(s.as_str(), KNOWN);
            }
        }
        if names_a_secret(&l) && !leave(&l) {
            l = label_alone(&l);
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

/// Whether a line names a kind of secret, as [`redact`] looks for one.
fn names_a_secret(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    SENSITIVE.iter().any(|w| lower.contains(w))
}

/// The line's label, so that it can still be recognised, and the rest of
/// it dropped.
fn label_alone(line: &str) -> String {
    let keep = line.find([':', '=', ' ']).map_or(line, |i| &line[..i]);
    format!("{keep} {DROPPED}")
}

/// A line that names a secret and holds none, and says all there is to say
/// by naming it: a switch of its own, whole, or a neighbour told to send its
/// BGP communities.
fn is_switch(line: &str) -> bool {
    const SWITCHES: [&str; 4] = [
        "service password-encryption",
        "service password-recovery",
        "password encryption aes",
        "password strength-check",
    ];
    let lower = line.trim().to_ascii_lowercase();
    let line = lower.strip_prefix("no ").unwrap_or(&lower);
    SWITCHES.contains(&line)
        || line
            .split_once("send-community")
            .is_some_and(|(before, after)| {
                !names_a_secret(before)
                    && after
                        .split_whitespace()
                        .all(|w| ["both", "extended", "standard", "large"].contains(&w))
            })
}

/// A line that names a secret and holds none: a switch, or a setting about
/// passwords or BGP communities whose value is no secret and must be kept
/// to tell one setting from another.
fn holds_no_value(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    is_switch(line)
        || RE
            .get_or_init(|| {
                Regex::new(concat!(
                    r"(?i)^\s*(?:no )?(?:",
                    r"security passwords min-length \d+",
                    r"|(?:aaa )?password-policy(?: [\w.-]+)*",
                    r"|userpassphrase(?: (?:min|max)-length \d+)+",
                    r"|ip (?:ext|large-)?community-list \S.*",
                    r"|match (?:ext|large-)?community [\w :.-]+",
                    r"|username \S+(?: privilege \d+| role [\w-]+)* nopassword(?: privilege \d+| role [\w-]+)*",
                    r")\s*$"
                ))
                .expect("a fixed pattern")
            })
            .is_match(line)
}

/// What a line may still say after its secret's value was marked: the
/// words its command has a place for there, and nothing else. A value that
/// held a space has its rest after the mark, so whatever is not known to
/// belong to the command is taken for that.
fn says_no_more(before: &str, after: &str) -> bool {
    static SNMP: OnceLock<Regex> = OnceLock::new();
    static LOGIN: OnceLock<Regex> = OnceLock::new();
    let after = after.trim_end();
    if after.is_empty() || after == ";" || after == "; ## SECRET-DATA" {
        return true;
    }
    let first = before.trim_start().to_ascii_lowercase();
    if first.starts_with("snmp") || first.starts_with("set snmp") {
        return SNMP
            .get_or_init(|| {
                Regex::new(concat!(
                    r"(?i)^(?: view [\w.-]+| group [\w.-]+| use-(?:ipv[46])?acl [\w.-]+",
                    r"| authorization read-(?:only|write)| operator| manager| (?:un)?restricted)*",
                    r"(?: r[ow](?: ipv6 [\w.-]+)?(?: [\w.-]+)?)?$"
                ))
                .expect("a fixed pattern")
            })
            .is_match(after);
    }
    ["username ", "enable ", "passwd "]
        .iter()
        .any(|w| first.starts_with(w))
        && LOGIN
            .get_or_init(|| {
                Regex::new(r"(?i)^(?: encrypted| pbkdf2| level \d+| privilege \d+| role [\w.-]+)+$")
                    .expect("a fixed pattern")
            })
            .is_match(after)
}

/// A line that names one secret, whose value the scrub has marked: the one
/// keyword, then the mark, and no other keyword after it.
fn is_marked(line: &str) -> bool {
    let Some((before, after)) = line.split_once(crate::fortigate_ipsec::REMOVED) else {
        return false;
    };
    let lower = before.to_ascii_lowercase();
    // A second keyword before the mark may have a value of its own between
    // them.
    let named: usize = [
        "passw",
        "secret",
        "community",
        "passphrase",
        "auth-key",
        "authentication-key",
    ]
    .iter()
    .map(|w| lower.matches(w).count())
    .sum();
    named == 1 && !names_a_secret(after) && says_no_more(before, after)
}

/// A reply as the strictest [`redact`] leaves it, whichever of the ways to
/// mask it went through before: each line that names a secret, or once did,
/// as [`DROPPED`] behind its first word. Two readings of one device kept at
/// different times are compared as this.
pub fn least_told(output: &str, secrets: &[String]) -> String {
    let mut out = String::with_capacity(output.len());
    for l in redact(output, secrets).lines() {
        if l.ends_with(DROPPED) {
            out.push_str(&label_alone(l));
        } else {
            out.push_str(l);
        }
        out.push('\n');
    }
    out
}

/// A mark a secret left behind, whichever way it was taken out.
pub fn is_masked(line: &str) -> bool {
    [
        crate::fortigate_ipsec::REMOVED,
        "&lt;removed-by-corelens&gt;",
        DROPPED,
        KNOWN,
    ]
    .iter()
    .any(|m| line.contains(m))
}

/// What a kept line that matches another as what is left of it says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    /// All but a secret's value: the rest of the line is the same, or it is
    /// a switch, or it was cut because it held a secret, as `line` does.
    ButTheSecret,
    /// Its first word alone, of a line that names a secret and holds none:
    /// the setting it held may be another (`security passwords min-length`).
    NothingElse,
}

/// Whether `kept`, a line as [`redact`] left it, is what it leaves of
/// `line`: the same first word with a secret's value dropped, or the same
/// text around the known secrets taken out; and what that says of the two.
/// Both without their indent.
pub fn left_as(kept: &str, line: &str) -> Option<Left> {
    if let Some(label) = kept.strip_suffix(DROPPED) {
        // The label of an indented line was its indent, which is nothing.
        let label = label.trim();
        let first = line.find([':', '=', ' ']).map_or(line, |i| &line[..i]);
        if !label.is_empty() && label != first {
            return None;
        }
        return if is_masked(line) || is_switch(line) {
            Some(Left::ButTheSecret)
        } else {
            names_a_secret(line).then_some(Left::NothingElse)
        };
    }
    same_but_the_known(kept, line).then_some(Left::ButTheSecret)
}

/// Whether `kept` is `line` with each known secret in it replaced.
fn same_but_the_known(kept: &str, line: &str) -> bool {
    if !kept.contains(KNOWN) {
        return false;
    }
    let mut rest = line;
    let mut parts = kept.split(KNOWN);
    let Some(after) = parts.next().and_then(|first| rest.strip_prefix(first)) else {
        return false;
    };
    rest = after;
    let parts: Vec<&str> = parts.collect();
    for (i, part) in parts.iter().enumerate() {
        // Something stood where the mark is.
        let Some(next) = rest
            .char_indices()
            .nth(1)
            .map(|(at, _)| at)
            .or_else(|| (!rest.is_empty()).then_some(rest.len()))
        else {
            return false;
        };
        let last = i + 1 == parts.len();
        if last {
            return rest[next..].ends_with(part);
        }
        let Some(at) = rest[next..].find(part) else {
            return false;
        };
        rest = &rest[next + at + part.len()..];
    }
    false
}

/// `<data dir>/diagnostics/crawl-<stamp>/replies`: one folder per
/// run, the debug log beside it.
pub fn folder_under(root: &Path, stamp: u64) -> PathBuf {
    diagnostic_folder(root, stamp).join("replies")
}

/// The run's diagnostic folder, which holds the debug log and the replies.
pub fn diagnostic_folder(root: &Path, stamp: u64) -> PathBuf {
    root.join("diagnostics").join(format!("crawl-{stamp}"))
}

/// Makes a file readable by its owner alone, where the system has such a
/// thing. A reply is redacted, and is still a customer's device talking.
pub fn owner_only(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_left(kept: &str, line: &str) -> bool {
        left_as(kept, line).is_some()
    }

    #[test]
    fn a_known_password_never_reaches_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let cap = SupportCapture::open(
            dir.path().join("sup"),
            vec!["not-a-real-password".into(), "not-a-real-community".into()],
        )
        .unwrap();
        cap.record(
            "192.0.2.10",
            "show version",
            "Cisco IOS Software\nsnmp-server community not-a-real-community RO\nenable secret 5 $1$abcd\nline vty\n password not-a-real-password\nModel number : WS-C2960X\n",
        );
        assert_eq!(
            cap.record("192.0.2.10", "show ip arp", "x").as_deref(),
            Some("192.0.2.10/002-show-ip-arp.txt")
        );
        let files: Vec<PathBuf> = std::fs::read_dir(dir.path().join("sup").join("192.0.2.10"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 2);
        let first = files
            .iter()
            .find(|f| f.ends_with("001-show-version.txt"))
            .expect("the version file");
        let text = std::fs::read_to_string(first).unwrap();
        assert!(!text.contains("not-a-real-password"));
        assert!(!text.contains("not-a-real-community"));
        assert!(!text.contains("$1$abcd"));
        assert!(text.contains("Model number : WS-C2960X"));
        assert!(text.contains("# command: show version"));
        assert_eq!(
            cap.summary(),
            Summary {
                folder: dir.path().join("sup").display().to_string(),
                files: 2,
                problem: None
            }
        );
    }

    #[test]
    fn a_scrubbed_reply_keeps_what_a_line_says_besides_its_secret() {
        let mark = crate::fortigate_ipsec::REMOVED;
        let scrubbed = format!(
            "enable secret 9 {mark}\nusername ops privilege 15 secret 9 {mark}\nservice password-encryption\nno service password-encryption\nsnmp-server community {mark} RO 10\n neighbor 192.0.2.2 send-community both\n neighbor 192.0.2.2 password 7 {mark}\nkey chain KC\n"
        );
        assert_eq!(redact_scrubbed(&scrubbed, &[]), scrubbed);
        // A keyword no rule read, or a second one beside the marked value:
        // the line is cut as ever.
        for (line, left) in [
            ("ldap secret not-a-real-secret", "ldap [value removed]"),
            ("set password not-a-real-password", "set [value removed]"),
            (
                &*format!("user a password not-a-real-password community {mark}"),
                "user [value removed]",
            ),
            (
                &*format!("snmp community {mark} secret not-a-real-secret"),
                "snmp [value removed]",
            ),
            (
                "neighbor 192.0.2.2 send-community not-a-real-secret",
                "neighbor [value removed]",
            ),
        ] {
            assert_eq!(redact_scrubbed(line, &[]), format!("{left}\n"));
        }
        // And a known secret goes wherever it stands.
        assert_eq!(
            redact_scrubbed(
                "banner not-a-real-password",
                &["not-a-real-password".into()]
            ),
            "banner [redacted]\n"
        );
    }

    /// A value with a space in it: the scrub's rules that take one word leave
    /// the rest of it after the mark, and the line is cut there.
    #[test]
    fn a_line_is_kept_whole_only_where_nothing_of_a_value_can_be_left() {
        let mark = crate::fortigate_ipsec::REMOVED;
        for (line, left) in [
            (
                format!(" ppp chap password 0 {mark} two words"),
                " [value removed]",
            ),
            (
                format!("wpa-passphrase {mark} pass phrase\""),
                "wpa-passphrase [value removed]",
            ),
            (
                format!("set snmp community {mark} comm string\" authorization read-only"),
                "set [value removed]",
            ),
            (
                format!("snmp-server community {mark} comm\" operator"),
                "snmp-server [value removed]",
            ),
            (
                format!("snmp-server community {mark} my own words RO"),
                "snmp-server [value removed]",
            ),
            (
                format!("username ops password 0 {mark} and more"),
                "username [value removed]",
            ),
        ] {
            assert_eq!(redact_scrubbed(&line, &[]), format!("{left}\n"));
        }
        // What the command itself says after the value stays.
        for line in [
            format!("snmp-server community {mark} view ALL RO ipv6 V6-ACL 10"),
            format!("snmp-server community {mark} group network-operator"),
            format!("snmp-server community {mark} RW NMS-ACL"),
            format!("set snmp community {mark} authorization read-only"),
            format!("username ops secret 5 {mark} role network-admin"),
            format!("username ops password {mark} encrypted privilege 15"),
            format!("enable password {mark} encrypted"),
        ] {
            assert_eq!(redact_scrubbed(&line, &[]), format!("{line}\n"));
        }
    }

    /// Settings about passwords and communities hold no secret: cut to the
    /// first word, two that differ could not be told apart.
    #[test]
    fn a_setting_that_only_names_a_secret_is_kept_whole() {
        for line in [
            "security passwords min-length 14",
            "aaa password-policy strong-one",
            "password-policy minimum-length 12",
            "ip community-list standard CUST permit 65000:100",
            "ip extcommunity-list expanded RT permit ^65000:.*$",
            " match community CUST exact-match",
            "username guest privilege 1 nopassword",
        ] {
            assert_eq!(redact_scrubbed(line, &[]), format!("{line}\n"));
        }
        assert_eq!(
            redact_scrubbed("username guest password not-a-real-password", &[]),
            "username [value removed]\n"
        );
    }

    #[test]
    fn two_ways_of_masking_one_reply_are_told_to_be_the_same() {
        let mark = crate::fortigate_ipsec::REMOVED;
        let scrubbed = format!(
            "hostname SW1\nenable secret 9 {mark}\nservice password-encryption\nline vty 0 4\n password 7 {mark}\n"
        );
        // As a reply was kept before, and as it is kept now.
        let before = redact(&scrubbed, &[]);
        let now = redact_scrubbed(&scrubbed, &[]);
        assert_ne!(before, now);
        assert_eq!(least_told(&before, &[]), least_told(&now, &[]));
        assert!(least_told(&now, &[]).contains("hostname SW1\nenable [value removed]\n"));
        for (kept, line) in before.lines().zip(scrubbed.lines()) {
            assert!(
                kept == line || is_left(kept.trim(), line.trim()),
                "{kept} is what is left of {line}"
            );
        }
        assert!(!is_left("enable [value removed]", "username a secret 9 x"));
        assert!(!is_left("enable [value removed]", "enable algorithm-type"));
        assert!(is_left("banner [redacted] end", "banner some thing end"));
        assert!(!is_left("banner [redacted] end", "banner end"));
        assert!(!is_left("banner [redacted]", "motd x"));
        assert!(is_left("a [redacted] b [redacted]", "a 1 b 2"));
        assert!(!is_left("a [redacted] b [redacted]", "a 1 c 2"));
    }

    /// A FortiGate's tunnel list prints each SA's live keys after `key=`.
    #[test]
    fn the_keys_of_an_ipsec_sa_never_reach_the_file() {
        let list = include_str!("../fixtures/fortigate_site/diagnose_vpn_tunnel_list.txt");
        let dir = tempfile::tempdir().unwrap();
        let cap = SupportCapture::open(dir.path().join("sup"), vec![]).unwrap();
        let file = cap
            .record("192.0.2.1", "diagnose vpn tunnel list", list)
            .expect("written");
        let text = std::fs::read_to_string(dir.path().join("sup").join(file)).unwrap();
        for key in [
            "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
            "00112233445566778899aabbccddeeff00112233",
            "fedcba98765432100123456789abcdef",
            "ffeeddccbbaa99887766554433221100",
        ] {
            assert!(!text.contains(key), "{key} survived:\n{text}");
        }
        assert!(text.contains("dec: spi=8e5f1c2a esp=aes key=16"), "{text}");
        assert!(text.contains("proxyid=LAB-TUN1"), "{text}");
    }

    #[test]
    fn a_configuration_is_never_written_whatever_it_answered() {
        let dir = tempfile::tempdir().unwrap();
        let cap = SupportCapture::open(dir.path().join("sup"), vec![]).unwrap();
        for c in [
            "show running-config",
            "show startup-config",
            "show full-configuration",
            "show",
            "export",
            "/export",
            "show configuration",
            "show config running",
        ] {
            cap.record("h", c, "hostname X\n");
            assert!(is_configuration(c), "{c}");
        }
        assert_eq!(cap.summary().files, 0);
        assert!(!dir.path().join("sup").join("h").exists());
        assert!(!is_configuration("show version"));
        assert!(!is_configuration("/ip route print without-paging"));
    }

    #[test]
    fn names_are_safe_and_a_write_that_fails_is_reported() {
        assert_eq!(
            component("/ip route print without-paging"),
            "ip-route-print-without-paging"
        );
        assert_eq!(component("../../etc"), "etc");
        assert_eq!(
            component("show ip arp | include 10."),
            "show-ip-arp-include-10"
        );
        // A file where the folder should be: the write fails and the summary says so.
        let dir = tempfile::tempdir().unwrap();
        let cap = SupportCapture::open(dir.path().join("sup"), vec![]).unwrap();
        std::fs::write(dir.path().join("sup").join("h"), "not a folder").unwrap();
        assert_eq!(
            cap.record("h", "show version", "x"),
            None,
            "a failed write names no file"
        );
        let s = cap.summary();
        assert_eq!(s.files, 1);
        assert!(s.problem.unwrap().contains("could not write"));
    }
}
