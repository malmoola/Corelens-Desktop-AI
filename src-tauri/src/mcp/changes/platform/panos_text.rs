//! PAN-OS's configuration in one form.
//!
//! The operational `show config running` prints a tree of braces whatever
//! output format the session asked for, `show config diff` prints
//! `set config …` lines with the whole path, and what an engineer types is
//! the short path of configuration mode (`set shared …`, `set rulebase …`).
//! A comparison needs all three alike, so the first two are written as the
//! third: one setting to a line, one line for each member of a list. Met
//! on a PA-220 with PAN-OS 10.2.

/// Lines as the device means them: a quoted value that runs over several
/// (a certificate) is one, its line ends written `\n`. The second is
/// whether a quote was still open at the end.
fn whole_lines(text: &str) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut open: Option<String> = None;
    for l in text.lines() {
        let l = l.trim_end_matches('\r');
        let line = match open.take() {
            Some(o) => format!("{o}\\n{l}"),
            None => l.to_string(),
        };
        if quoted_open(&line) {
            open = Some(line);
        } else {
            out.push(line);
        }
    }
    let cut = open.is_some();
    out.extend(open);
    (out, cut)
}

fn quoted_open(line: &str) -> bool {
    let (mut open, mut escaped) = (false, false);
    for c in line.chars() {
        match c {
            '\\' if !escaped => {
                escaped = true;
                continue;
            }
            '"' if !escaped => open = !open,
            _ => {}
        }
        escaped = false;
    }
    open
}

/// The words of a line, a quoted value as one.
fn words(line: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut word, mut open, mut escaped) = (String::new(), false, false);
    for c in line.chars() {
        if c.is_whitespace() && !open {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            escaped = false;
            continue;
        }
        if c == '"' && !escaped {
            open = !open;
        }
        escaped = c == '\\' && !escaped;
        word.push(c);
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// A full path as configuration mode shortens it on a firewall with one
/// virtual system.
fn short(path: &[String]) -> &[String] {
    let path = match path {
        [first, rest @ ..] if first == "config" => rest,
        all => all,
    };
    match path {
        [d, l, v, one, rest @ ..]
            if d == "devices" && l == "localhost.localdomain" && v == "vsys" && one == "vsys1" =>
        {
            rest
        }
        [d, l, rest @ ..] if d == "devices" && l == "localhost.localdomain" => rest,
        all => all,
    }
}

/// `mark` and the `set` line of a path, one for each member of a list.
fn lines_of(mark: &str, path: &[String], out: &mut Vec<String>) {
    let path = short(path);
    let list = path
        .iter()
        .rposition(|w| w == "[")
        .filter(|_| path.last().is_some_and(|w| w == "]"));
    match list {
        Some(at) => {
            let head = path[..at].join(" ");
            if at + 2 == path.len() {
                out.push(format!("{mark}set {head}"));
            }
            for m in &path[at + 1..path.len() - 1] {
                out.push(format!("{mark}set {head} {m}"));
            }
        }
        None if path.is_empty() => {}
        None => out.push(format!("{mark}set {}", path.join(" "))),
    }
}

/// `show config running` as `set` lines; any other text as it is. An answer
/// that ends inside a block or a quote is cut off, and an error: what is
/// missing from it would read as taken out.
pub fn as_set_lines(text: &str) -> Result<String, String> {
    let (lines, _) = whole_lines(text);
    let Some(from) = lines.iter().position(|l| l.trim() == "config {") else {
        return Ok(text.replace("\r\n", "\n"));
    };
    let mut out = Vec::new();
    let mut at: Vec<Vec<String>> = Vec::new();
    for l in &lines[from..] {
        let t = l.trim();
        let path = |last: &str, at: &[Vec<String>]| -> Vec<String> {
            at.iter().flatten().cloned().chain(words(last)).collect()
        };
        if t == "}" {
            at.pop();
            if at.is_empty() {
                return Ok(out.join("\n"));
            }
        } else if let Some(empty) = t
            .strip_suffix("{ }")
            .or_else(|| t.strip_suffix("{}"))
            .or_else(|| t.strip_suffix(';'))
        {
            lines_of("", &path(empty, &at), &mut out);
        } else if let Some(block) = t.strip_suffix('{') {
            at.push(words(block));
        }
    }
    Err("the configuration the device printed ends before its last block is closed, so it is not whole".into())
}

/// `show config diff` with its paths as configuration mode writes them; a
/// line of another form as it is.
///
/// What is marked stays marked. A value over several lines is joined only
/// where every line of it is unmarked and it ends: otherwise the group is
/// left as it was printed, and its marked lines, which nobody approved in
/// that form, hold the rollback.
pub fn short_diff(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    let mut out = Vec::new();
    let mut n = 0;
    while n < lines.len() {
        let first = lines[n];
        let (mark, rest) = match first.chars().next() {
            Some('+') => ("+", &first[1..]),
            Some('-') => ("-", &first[1..]),
            _ => (" ", first),
        };
        let Some(path) = rest.trim().strip_prefix("set config ") else {
            out.push(first.to_string());
            n += 1;
            continue;
        };
        let mut whole = path.to_string();
        let mut end = n + 1;
        while quoted_open(&whole) {
            match lines.get(end) {
                Some(l) if !marked(l) && !starts_a_setting(l) => {
                    whole = format!("{whole}\\n{l}");
                    end += 1;
                }
                _ => break,
            }
        }
        if quoted_open(&whole) {
            // The group as printed, up to the next setting.
            out.push(first.to_string());
            n += 1;
            while lines.get(n).is_some_and(|l| !starts_a_setting(l)) {
                out.push(lines[n].to_string());
                n += 1;
            }
            continue;
        }
        lines_of(mark, &words(&whole), &mut out);
        n = end;
    }
    out.join("\n")
}

/// Whether a line of a comparison begins a setting, whatever its mark.
fn starts_a_setting(line: &str) -> bool {
    line.strip_prefix(['+', '-', ' '])
        .unwrap_or(line)
        .trim_start()
        .starts_with("set config ")
}

/// Whether a line inside a value is marked as changed. The five dashes a
/// certificate begins and ends with are its own.
fn marked(line: &str) -> bool {
    line.starts_with(['+', '-'])
        && !line.starts_with("-----BEGIN ")
        && !line.starts_with("-----END ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = "config {\r\n  mgt-config {\r\n    users {\r\n      reader {\r\n        permissions {\r\n          role-based {\r\n            superuser yes;\r\n          }\r\n        }\r\n      }\r\n    }\r\n  }\r\n  shared {\r\n    certificate {\r\n      Example-CA {\r\n        public-key \"-----BEGIN CERTIFICATE-----\r\nAAAA\r\n-----END CERTIFICATE-----\r\n\";\r\n        ca yes;\r\n      }\r\n    }\r\n    log-settings {\r\n    }\r\n  }\r\n  devices {\r\n    localhost.localdomain {\r\n      deviceconfig {\r\n        system {\r\n          hostname FW-1;\r\n        }\r\n      }\r\n      vsys {\r\n        vsys1 {\r\n          rulebase {\r\n            security {\r\n              rules {\r\n                \"Web out\" {\r\n                  source [ LAN \"Guest net\" ];\r\n                  description \"a; {b} \\\"c\\\"\";\r\n                }\r\n              }\r\n            }\r\n          }\r\n        }\r\n      }\r\n    }\r\n  }\r\n}\r\n";

    #[test]
    fn a_tree_is_written_as_the_lines_configuration_mode_takes() {
        assert_eq!(
            as_set_lines(TREE).unwrap().lines().collect::<Vec<_>>(),
            [
                "set mgt-config users reader permissions role-based superuser yes",
                "set shared certificate Example-CA public-key \"-----BEGIN CERTIFICATE-----\\nAAAA\\n-----END CERTIFICATE-----\\n\"",
                "set shared certificate Example-CA ca yes",
                "set deviceconfig system hostname FW-1",
                "set rulebase security rules \"Web out\" source LAN",
                "set rulebase security rules \"Web out\" source \"Guest net\"",
                "set rulebase security rules \"Web out\" description \"a; {b} \\\"c\\\"\"",
            ]
        );
        let lines = "set shared x y\r\nset network z";
        assert_eq!(as_set_lines(lines).unwrap(), lines.replace("\r\n", "\n"));
        assert_eq!(
            as_set_lines("config {\n  shared {\n    x [ ];\n  }\n}\n").unwrap(),
            "set shared x"
        );
    }

    #[test]
    fn a_comparison_reads_in_the_same_form() {
        let diff = " set config shared a b\r\n+set config shared a c\r\n-set config devices localhost.localdomain vsys vsys1 rulebase security rules \"Web out\" source [ LAN \"Guest net\" ]\r\n+set config devices localhost.localdomain network mtu 1500\r\n[edit]\r\n";
        assert_eq!(
            short_diff(diff).lines().collect::<Vec<_>>(),
            [
                " set shared a b",
                "+set shared a c",
                "-set rulebase security rules \"Web out\" source LAN",
                "-set rulebase security rules \"Web out\" source \"Guest net\"",
                "+set network mtu 1500",
                "[edit]",
            ]
        );
    }

    /// A configuration that ends early, inside a block or a quote, is none.
    #[test]
    fn a_tree_that_was_cut_off_is_not_taken_for_a_whole_one() {
        for at in [
            TREE.len() - 3,
            TREE.len() / 2,
            TREE.find("AAAA").unwrap() + 2,
            10,
        ] {
            assert!(as_set_lines(&TREE[..at]).is_err(), "{at}");
        }
    }

    /// Whatever is marked in a comparison is still marked after it was
    /// rewritten, or a rollback would undo it unseen.
    #[test]
    fn no_mark_of_a_comparison_is_lost() {
        let marks = |t: &str| {
            t.lines()
                .filter(|l| {
                    super::marked(l) || (l.starts_with(['+', '-']) && super::starts_a_setting(l))
                })
                .count()
        };
        let certificate = " set config shared certificate A public-key \"-----BEGIN CERTIFICATE-----\r\n-AAAA\r\n+BBBB\r\n-----END CERTIFICATE-----\r\n\"\r\n+set config shared b c\r\n";
        let odd_quote =
            " set config shared a \"b\r\n+set config shared c d\r\n-set config shared e \"f\r\n";
        let cut = "+set config shared a \"b\r\n+c";
        for text in [certificate, odd_quote, cut] {
            let out = short_diff(text);
            assert!(
                out.lines().filter(|l| l.starts_with(['+', '-'])).count() >= marks(text),
                "{out}"
            );
        }
        assert!(short_diff(certificate).contains("\n+BBBB\n"));
        assert!(short_diff(certificate).ends_with("+set shared b c"));
        // One nobody touched is joined, and holds nothing back.
        let same = certificate
            .replace("-AAAA", "AAAA")
            .replace("+BBBB", "BBBB");
        assert_eq!(
            short_diff(&same).lines().count(),
            2,
            "{}",
            short_diff(&same)
        );
    }

    /// What is masked in one form is masked in the other.
    #[test]
    fn a_secret_of_the_tree_is_masked_in_its_line() {
        let secrets = crate::mcp::redact::Secrets::default();
        for (name, value) in [
            ("phash", "$5$abcdefgh$notarealhash"),
            ("private-key", "-AQ==notarealkeynotarealkey"),
            ("bind-password", "-AQ==notarealpassword"),
            ("secret", "-AQ==notarealsecret"),
            ("authpwd", "-AQ==notarealauth"),
        ] {
            let tree = format!(
                "config {{\n  shared {{\n    x {{\n      {name} {value};\n    }}\n  }}\n}}\n"
            );
            let line = as_set_lines(&tree).unwrap();
            // Masked, or withheld whole.
            let shown = crate::mcp::redact::gate(&line, &secrets).unwrap_or_default();
            assert!(!shown.contains(value), "{name}: {shown}");
        }
    }
}
