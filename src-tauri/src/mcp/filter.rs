//! The output filters on a command an assistant runs, applied by Corelens
//! rather than by the device.
//!
//! A device answers `show running-config | include <text>` with the lines
//! holding the text. A line holding a password, key or community is masked
//! on its way out, but whether it came back at all says whether the text
//! was part of it: a guess at the secret is confirmed without the secret
//! ever being seen. `| exclude`, `| begin`, `| section` and `| count` say
//! the same by what they leave out, where they start or what they count.
//!
//! So the command goes to the device without its filters, the whole output
//! is cleaned of its secrets as the client would get it, and the filters
//! are applied to that. A line holding a secret can then match only on the
//! words around the mark, the same whatever the secret is, and a guess at
//! the secret matches nothing.
//!
//! What only changes the output's form (`| display set`, `| json`,
//! `| no-more`) stays on the device where it comes before every filter. A
//! form the device would apply after a filter cannot be: that command is
//! refused, saying why. A configuration, or a read of SNMP, AAA, users or
//! keys, is cleaned of its secrets as text: in XML or JSON its communities
//! and keys stand in shapes the cleaning does not read, so such a read in
//! such a form is refused. Nothing that cuts lines short (`| trim`) is
//! sent: a line without the words a secret is known by is no longer known
//! to hold one. Nor is `| utility`, whose output Corelens cannot tell.
//!
//! Patterns are read as the `regex` crate reads them, which is close to
//! the extended expressions the platforms use; IOS's `_` (any delimiter)
//! is read as such on IOS. Matching is case-sensitive unless `grep -i`
//! asks otherwise. The result can differ from what a device would print
//! for an unusual pattern; it never depends on a secret.

use corelens_discover::dialect::Family;
use regex::{Regex, RegexBuilder};

/// How a platform's command line splits a command into its filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Syntax {
    /// One filter, everything after its keyword the pattern, `|` included
    /// (IOS, ASA, ArubaOS-Switch).
    OneStage,
    /// Filters one after another; a `|` that is not followed by a filter's
    /// keyword is an alternation inside the pattern before it.
    Stages,
    /// A shell's pipeline (OpenWrt): quotes kept together, every stage a
    /// program.
    Shell,
}

fn syntax(family: Option<Family>) -> Syntax {
    match family {
        None => Syntax::Shell,
        Some(Family::CiscoIos | Family::CiscoAsa | Family::ArubaOsSwitch) => Syntax::OneStage,
        Some(_) => Syntax::Stages,
    }
}

/// Stages that only change the output's form, left to the device while
/// no filter comes before them. Every one is a keyword of a device's own
/// command line. Not `sort`, `uniq` or `wc`: those are programs of a shell,
/// which a platform that hands an unknown stage to its shell would run with
/// whatever options and file names follow.
const SENT: &[&str] = &[
    "json",
    "json-pretty",
    "xml",
    "display",
    "no-more",
    "nomore",
    "format-json",
    "refresh",
];

/// The words that ask for the output in a structured form: a stage of
/// [`SENT`], a word of `| display`, or a word of the command itself (`show
/// running-config json` on AOS-CX).
const STRUCTURED: &[&str] = &["json", "json-pretty", "xml", "format-json"];

/// Words of a read that print secrets the cleaning knows only in text:
/// SNMP, AAA, users and logins, keys and key exchanges.
const HOLDS_SECRETS: &[&str] = &[
    "snmp",
    "community",
    "aaa",
    "tacacs",
    "radius",
    "user",
    "local-user",
    "login",
    "password",
    "secret",
    "key",
    "crypto",
    "isakmp",
    "ikev2",
    "ipsec",
    "pre-shared",
];

/// Whether `head` (the command before its pipes) reads a configuration,
/// or something that holds secrets.
fn holds_configuration(head: &str) -> bool {
    let lower = head.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let Some((first, rest)) = words.split_first() else {
        return false;
    };
    if !(first.len() >= 2 && "show".starts_with(first)) {
        return false;
    }
    let config = rest.first().is_some_and(|w| {
        let at_least = |whole: &str, n: usize| w.len() >= n && whole.starts_with(w);
        at_least("running-config", 2)
            || at_least("startup-config", 4)
            || at_least("configuration", 4)
            || at_least("session-config", 4)
            || at_least("full-configuration", 4)
            || at_least("checkpoint", 3)
    });
    // `show system rollback 1`, `show system configuration rescue`.
    let kept = rest.iter().skip(1).any(|w| {
        w.len() >= 4
            && ["rollback", "rescue", "configuration"]
                .iter()
                .any(|k| k.starts_with(w))
    });
    // A word may be shortened, as the device takes it; `log` is the log.
    let holds = |w: &str| {
        HOLDS_SECRETS.iter().any(|s| {
            w.starts_with(s) || (w.len() >= 3 && w != "log" && s.starts_with(w)) || w == "sn"
        })
    };
    config || kept || rest.iter().any(|w| holds(w))
}

/// The structured form a stage or the command asks for, if any.
///
/// Any shortened form of one counts: a device completes `| display js`.
fn structured_form(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    lower
        .split_whitespace()
        .skip(1)
        .chain(
            lower
                .split_whitespace()
                .next()
                .filter(|w| STRUCTURED.contains(w)),
        )
        .find(|w| {
            STRUCTURED
                .iter()
                .any(|s| s.starts_with(w) && (*s != "format-json" || w.len() > 6))
        })
        .map(str::to_string)
}

/// Of [`SENT`], those that change nothing of what Corelens returns, so
/// they can be left out after a filter.
const NOTHING_AFTER: &[&str] = &["no-more", "nomore"];

/// The filters Corelens applies itself.
const LOCAL: &[&str] = &[
    "include", "inc", "i", "match", "exclude", "exc", "e", "except", "begin", "b", "find",
    "section", "sec", "count", "c", "last", "grep", "head", "tail",
];

#[derive(Debug)]
struct Grep {
    re: Regex,
    invert: bool,
    count: bool,
    numbers: bool,
    only: bool,
    before: usize,
    after: usize,
    max: Option<usize>,
    /// FortiOS's `-f`: the match inside the configuration blocks around it.
    block: bool,
}

#[derive(Debug)]
enum Stage {
    Keep { re: Regex, invert: bool },
    Begin(Regex),
    Section(Regex),
    Count(Option<Regex>),
    Last(usize),
    Head(usize),
    Tail(usize),
    Grep(Grep),
}

/// The filters Corelens applies, in order, and how they were written.
#[derive(Debug)]
pub struct Local {
    shown: String,
    stages: Vec<Stage>,
}

/// What a command becomes: what is sent to the device, and the filters
/// applied afterwards, if it carries any.
#[derive(Debug)]
pub struct Split {
    pub sent: String,
    pub local: Option<Local>,
}

/// `command` split at its pipes, a `|` inside quotes not being one.
fn pipes(command: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut quote) = (0, None);
    for (i, c) in command.char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '|') => {
                out.push(&command[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&command[start..]);
    out
}

/// Words as a shell splits them, quotes taken off.
fn words(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut started = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some(x) if x == c => break,
                        Some(x) => cur.push(x),
                        None => return Err("a quote is not closed".into()),
                    }
                }
            }
            c if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                started = true;
                cur.push(c);
            }
        }
    }
    if started {
        out.push(cur);
    }
    Ok(out)
}

/// A pattern with one pair of quotes around the whole of it taken off.
fn unquoted(p: &str) -> &str {
    for q in ['"', '\''] {
        if p.len() >= 2 && p.starts_with(q) && p.ends_with(q) {
            return &p[1..p.len() - 1];
        }
    }
    p
}

/// IOS's `_`, outside a bracket and not escaped: a delimiter, the start or
/// the end of the line.
fn ios_underscores(p: &str) -> String {
    let mut out = String::new();
    let (mut escaped, mut bracket) = (false, false);
    for c in p.chars() {
        match c {
            _ if escaped => {
                escaped = false;
                out.push(c);
            }
            '\\' => {
                escaped = true;
                out.push(c);
            }
            '[' => {
                bracket = true;
                out.push(c);
            }
            ']' => {
                bracket = false;
                out.push(c);
            }
            '_' if !bracket => out.push_str(r"(?:^|$|[\s,{}()])"),
            c => out.push(c),
        }
    }
    out
}

fn compile(pattern: &str, ios: bool, ci: bool, shown: &str) -> Result<Regex, String> {
    if pattern.is_empty() {
        return Err(format!("`{shown}` gives no pattern"));
    }
    let p = if ios {
        ios_underscores(pattern)
    } else {
        pattern.to_string()
    };
    RegexBuilder::new(&p)
        .case_insensitive(ci)
        .size_limit(1 << 20)
        .build()
        .map_err(|_| format!("`{pattern}` in `{shown}` could not be read as a pattern"))
}

fn number(w: &str, shown: &str) -> Result<usize, String> {
    w.parse::<usize>()
        .ok()
        .filter(|n| *n <= 1_000_000)
        .ok_or_else(|| format!("`{w}` in `{shown}` is not a number of lines"))
}

/// `grep`'s options as the platforms share them, and FortiOS's `-f`.
fn grep(args: &[String], ios: bool, fortios: bool, shown: &str) -> Result<Grep, String> {
    let mut g = Grep {
        re: Regex::new("").expect("an empty pattern"),
        invert: false,
        count: false,
        numbers: false,
        only: false,
        before: 0,
        after: 0,
        max: None,
        block: false,
    };
    let (mut ci, mut fixed, mut word, mut whole) = (false, false, false, false);
    let mut patterns: Vec<String> = Vec::new();
    let mut it = args.iter();
    let mut options = true;
    while let Some(a) = it.next() {
        if options && a == "--" {
            options = false;
            continue;
        }
        if !(options && a.starts_with('-') && a.len() > 1) {
            patterns.push(a.clone());
            continue;
        }
        let mut flags = a[1..].chars();
        while let Some(f) = flags.next() {
            match f {
                'i' => ci = true,
                'v' => g.invert = true,
                'c' => g.count = true,
                'n' => g.numbers = true,
                'o' => g.only = true,
                'w' => word = true,
                'x' => whole = true,
                'E' => {}
                'F' => fixed = true,
                'f' if fortios => g.block = true,
                'A' | 'B' | 'C' | 'm' | 'e' => {
                    let rest: String = flags.by_ref().collect();
                    let value = if rest.is_empty() {
                        it.next()
                            .cloned()
                            .ok_or_else(|| format!("`-{f}` in `{shown}` is given no value"))?
                    } else {
                        rest
                    };
                    match f {
                        'A' => g.after = number(&value, shown)?,
                        'B' => g.before = number(&value, shown)?,
                        'C' => {
                            g.after = number(&value, shown)?;
                            g.before = g.after;
                        }
                        'm' => g.max = Some(number(&value, shown)?),
                        _ => patterns.push(value),
                    }
                }
                _ => {
                    return Err(format!(
                        "Corelens does not know what `-{f}` in `{shown}` does"
                    ))
                }
            }
        }
    }
    if patterns.is_empty() {
        return Err(format!("`{shown}` gives no pattern"));
    }
    let mut p = patterns.join(" ");
    if fixed {
        p = regex::escape(&p);
    }
    if word {
        p = format!(r"\b(?:{p})\b");
    }
    if whole {
        p = format!("^(?:{p})$");
    }
    g.re = compile(&p, ios && !fixed, ci, shown)?;
    Ok(g)
}

/// One filter, from its keyword and the rest of its text.
fn stage(
    keyword: &str,
    rest: &str,
    syn: Syntax,
    family: Option<Family>,
    shown: &str,
) -> Result<Stage, String> {
    let ios = family == Some(Family::CiscoIos);
    let pattern = if syn == Syntax::OneStage {
        rest
    } else {
        unquoted(rest)
    };
    let re = |p: &str| compile(p, ios, false, shown);
    Ok(match keyword {
        "include" | "inc" | "i" | "match" => Stage::Keep {
            re: re(pattern)?,
            invert: false,
        },
        "exclude" | "exc" | "e" | "except" => Stage::Keep {
            re: re(pattern)?,
            invert: true,
        },
        "begin" | "b" | "find" => Stage::Begin(re(pattern)?),
        "section" | "sec" => Stage::Section(re(pattern)?),
        "count" | "c" => Stage::Count(if pattern.is_empty() {
            None
        } else {
            Some(re(pattern)?)
        }),
        "last" => Stage::Last(number(rest.trim(), shown)?),
        "head" | "tail" => {
            let w = words(rest)?;
            let n = match w.as_slice() {
                [] => 10,
                [flag, n] if flag == "-n" => number(n, shown)?,
                [n] => number(n.strip_prefix('-').unwrap_or(n), shown)?,
                _ => return Err(format!("Corelens cannot read `{shown}`")),
            };
            if keyword == "head" {
                Stage::Head(n)
            } else {
                Stage::Tail(n)
            }
        }
        "grep" => Stage::Grep(grep(
            &words(rest)?,
            ios,
            family == Some(Family::FortiOs),
            shown,
        )?),
        _ => return Err(format!("`{shown}` is not a filter Corelens can apply")),
    })
}

/// What is sent and what Corelens applies, for `command` on `family`
/// (`None`: OpenWrt's shell). Refused, saying why, where a filter cannot
/// be applied here.
pub fn split(command: &str, family: Option<Family>) -> Result<Split, String> {
    let command = command.trim();
    let syn = syntax(family);
    let parts: Vec<&str> = match syn {
        Syntax::OneStage => match command.split_once('|') {
            Some((head, rest)) => vec![head, rest],
            None => vec![command],
        },
        _ => pipes(command),
    };
    let (head, rest) = parts.split_first().expect("one part at least");
    let keyword_of = |s: &str| s.split_whitespace().next().unwrap_or("").to_string();
    let known = |k: &str| SENT.contains(&k) || LOCAL.contains(&k);
    // A `|` not followed by a filter's keyword belongs to the pattern before it.
    let mut stages: Vec<String> = Vec::new();
    for part in rest {
        match stages.last_mut() {
            // Only a pattern takes a `|` into itself: after a form sent to
            // the device it would be sent too.
            Some(last)
                if syn == Syntax::Stages
                    && !known(&keyword_of(part))
                    && !SENT.contains(&keyword_of(last).as_str()) =>
            {
                last.push('|');
                last.push_str(part);
            }
            _ => stages.push(part.to_string()),
        }
    }
    let mut sent = head.trim().to_string();
    let mut local: Vec<Stage> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for s in &stages {
        let text = s.trim();
        let keyword = keyword_of(text);
        let after = text[keyword.len()..].trim();
        let this = format!("| {text}");
        if SENT.contains(&keyword.as_str()) {
            if local.is_empty() {
                sent.push_str(&format!(" {this}"));
            } else if !NOTHING_AFTER.contains(&keyword.as_str()) {
                return Err(format!(
                    "`{command}` was refused: Corelens applies a command's filters itself, to the output with its passwords, keys and community strings already removed, so that a filter cannot confirm a guess at one; `{this}` after a filter could only be applied by the device. Put `{this}` before the filters, or leave it out."
                ));
            }
            continue;
        }
        let one = stage(&keyword, after, syn, family, &this)
            .map_err(|why| format!("`{command}` was refused: {why}. Corelens applies a command's filters itself, to the output with its passwords, keys and community strings already removed, so that a filter cannot confirm a guess at one."))?;
        local.push(one);
        shown.push(this);
    }
    if holds_configuration(head) {
        let form = std::iter::once(*head)
            .chain(
                stages
                    .iter()
                    .filter(|s| SENT.contains(&keyword_of(s).as_str()))
                    .map(String::as_str),
            )
            .find_map(structured_form);
        if let Some(form) = form {
            return Err(format!(
                "`{command}` was refused: Corelens removes the passwords, keys and community strings of a configuration, and of what SNMP, AAA, users and keys print, from their text, and does not know them in the structured form `{form}` asks for. Ask for the same read as text (on Junos, `| display set`, or no form at all)."
            ));
        }
    }
    // EOS's own `section` after the configuration is a filter the device
    // would apply, to the text with its secrets in it.
    let asked = head.to_ascii_lowercase();
    let asked: Vec<&str> = asked.split_whitespace().collect();
    if asked.len() > 2
        && asked[0].len() >= 2
        && "show".starts_with(asked[0])
        && ((asked[1].len() >= 2 && "running-config".starts_with(asked[1]))
            || (asked[1].len() >= 4 && "startup-config".starts_with(asked[1])))
        && asked[2..]
            .iter()
            .any(|w| w.len() >= 3 && "section".starts_with(w))
    {
        return Err(format!("`{command}` was refused: `section` without a pipe is applied by the device, to the configuration with its secrets in it, and whether a line comes back could confirm a guess at one. Write it after a pipe (`| section …`), which Corelens applies itself."));
    }
    // A quote does not hide a `|` from a network device: whatever follows
    // one in the text sent has to be a form, never a filter.
    if family.is_some()
        && sent
            .split('|')
            .skip(1)
            .any(|s| !SENT.contains(&keyword_of(s).as_str()))
    {
        return Err(format!("`{command}` was refused: a quote stands around or before its `|`, so the device, not Corelens, would apply what follows, to output with its secrets in it. Leave the quote out."));
    }
    Ok(Split {
        sent,
        local: (!local.is_empty()).then(|| Local {
            shown: shown.join(" "),
            stages: local,
        }),
    })
}

/// The lines of a block of configuration: a line that is not indented and
/// the indented lines after it.
fn blocks(lines: &[String]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let child = l.starts_with([' ', '\t']);
        match out.last_mut() {
            Some((_, end)) if child && *end == i => *end = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

/// FortiOS `grep -f`: each match inside the `config` and `edit` lines
/// around it, each of those closed again.
fn fortios_block(lines: &[String], i: usize, out: &mut Vec<String>) {
    let mut chain: Vec<&String> = Vec::new();
    let mut depth = indent(&lines[i]);
    for l in lines[..i].iter().rev() {
        if depth == 0 {
            break;
        }
        let d = indent(l);
        if d < depth && !l.trim().is_empty() {
            chain.push(l);
            depth = d;
        }
    }
    chain.reverse();
    out.extend(chain.iter().map(|l| (*l).clone()));
    out.push(format!("{} <---", lines[i]));
    for l in chain.iter().rev() {
        let pad = &l[..indent(l)];
        match l.split_whitespace().next() {
            Some("edit") => out.push(format!("{pad}next")),
            Some("config") => out.push(format!("{pad}end")),
            _ => {}
        }
    }
}

fn apply_grep(g: &Grep, lines: &[String]) -> Vec<String> {
    let mut hits: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| g.re.is_match(l) != g.invert)
        .map(|(i, _)| i)
        .collect();
    if let Some(m) = g.max {
        hits.truncate(m);
    }
    if g.count {
        return vec![hits.len().to_string()];
    }
    let mut out = Vec::new();
    if g.block {
        for &i in &hits {
            fortios_block(lines, i, &mut out);
        }
        return out;
    }
    if g.only && !g.invert {
        for &i in &hits {
            for m in g.re.find_iter(&lines[i]) {
                out.push(if g.numbers {
                    format!("{}:{}", i + 1, m.as_str())
                } else {
                    m.as_str().to_string()
                });
            }
        }
        return out;
    }
    let mut last: Option<usize> = None;
    for &i in &hits {
        let from = i.saturating_sub(g.before);
        let to = (i + g.after).min(lines.len().saturating_sub(1));
        let from = match last {
            Some(l) if from <= l => l + 1,
            Some(_) if g.before + g.after > 0 => {
                out.push("--".into());
                from
            }
            _ => from,
        };
        for (j, line) in lines.iter().enumerate().take(to + 1).skip(from) {
            out.push(
                match (g.numbers, j == i || hits.binary_search(&j).is_ok()) {
                    (false, _) => line.clone(),
                    (true, true) => format!("{}:{line}", j + 1),
                    (true, false) => format!("{}-{line}", j + 1),
                },
            );
        }
        last = Some(last.map_or(to, |l| l.max(to)));
    }
    out
}

impl Local {
    /// The filters as the command wrote them.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The pattern, read as it is applied, where the filters are one
    /// `include` and nothing else.
    pub fn only_include(&self) -> Option<&Regex> {
        match self.stages.as_slice() {
            [Stage::Keep { re, invert: false }] => Some(re),
            _ => None,
        }
    }

    /// The filters applied to `lines`, the device's output already cleaned
    /// of its secrets.
    pub fn apply(&self, mut lines: Vec<String>) -> Vec<String> {
        for s in &self.stages {
            lines = match s {
                Stage::Keep { re, invert } => lines
                    .into_iter()
                    .filter(|l| re.is_match(l) != *invert)
                    .collect(),
                Stage::Begin(re) => match lines.iter().position(|l| re.is_match(l)) {
                    Some(i) => lines.split_off(i),
                    None => Vec::new(),
                },
                Stage::Section(re) => blocks(&lines)
                    .into_iter()
                    .filter(|(a, b)| lines[*a..*b].iter().any(|l| re.is_match(l)))
                    .flat_map(|(a, b)| lines[a..b].to_vec())
                    .collect(),
                Stage::Count(re) => {
                    let n = lines
                        .iter()
                        .filter(|l| re.as_ref().is_none_or(|r| r.is_match(l)))
                        .count();
                    vec![format!("Count: {n} lines")]
                }
                Stage::Last(n) | Stage::Tail(n) => {
                    let keep = lines.len().saturating_sub(*n);
                    lines.split_off(keep)
                }
                Stage::Head(n) => {
                    lines.truncate(*n);
                    lines
                }
                Stage::Grep(g) => apply_grep(g, &lines),
            };
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(command: &str, family: Option<Family>, text: &str) -> (String, Vec<String>) {
        let s = split(command, family).unwrap_or_else(|e| panic!("{command}: {e}"));
        let out = s
            .local
            .map(|l| l.apply(text.lines().map(str::to_string).collect()))
            .unwrap_or_default();
        (s.sent, out)
    }

    const CONFIG: &str = "hostname SW1\ninterface Gi1/0/1\n description uplink\n shutdown\ninterface Vlan10\n ip address 192.0.2.10 255.255.255.0\nrouter bgp 65000\n neighbor 192.0.2.1 remote-as 65001\nline vty 0 4\n";

    #[test]
    fn a_command_without_a_filter_is_sent_as_it_is() {
        let s = split("show ip arp", Some(Family::CiscoIos)).unwrap();
        assert_eq!(s.sent, "show ip arp");
        assert!(s.local.is_none());
    }

    #[test]
    fn a_stage_that_is_a_program_of_the_devices_shell_is_never_sent() {
        for family in [
            Family::AristaEos,
            Family::CiscoNxOs,
            Family::CiscoIos,
            Family::Junos,
        ] {
            // IOS reads everything after its one `|` as one stage.
            let chained: &[&str] = if family == Family::CiscoIos {
                &[]
            } else {
                &["show version | json | sort -u"]
            };
            for command in [
                "show running-config | sort --o=/mnt/flash/startup-config",
                "show version | sort",
                "show version | uniq -c",
                "show version | wc -l",
            ]
            .iter()
            .chain(chained)
            {
                let refused = split(command, Some(family)).err();
                assert!(
                    refused
                        .as_deref()
                        .is_some_and(|why| why.contains("is not a filter Corelens can apply")),
                    "{command} on {family:?}: {refused:?}"
                );
            }
            // After a filter the words are part of its pattern, applied here.
            let s = split("show version | include x | sort -o f", Some(family)).unwrap();
            assert_eq!(s.sent, "show version", "{family:?}");
        }
    }

    #[test]
    fn ios_takes_everything_after_the_keyword_as_one_pattern() {
        let (sent, out) = run(
            "show running-config | include ^hostname|^router",
            Some(Family::CiscoIos),
            CONFIG,
        );
        assert_eq!(sent, "show running-config");
        assert_eq!(out, ["hostname SW1", "router bgp 65000"]);
        let (_, out) = run(
            "show ip bgp | include _65001_",
            Some(Family::CiscoIos),
            "a 65001 b\na 165001 b\n65001\n",
        );
        assert_eq!(out, ["a 65001 b", "65001"]);
    }

    #[test]
    fn exclude_begin_section_and_count_read_as_the_platforms_read_them() {
        let ios = Some(Family::CiscoIos);
        let (_, out) = run("show run | exclude ^ +", ios, CONFIG);
        assert_eq!(out[0], "hostname SW1");
        assert!(out.iter().all(|l| !l.starts_with(' ')));
        let (_, out) = run("show run | begin router", ios, CONFIG);
        assert_eq!(
            out,
            [
                "router bgp 65000",
                " neighbor 192.0.2.1 remote-as 65001",
                "line vty 0 4"
            ]
        );
        let (_, out) = run("show run | section shutdown", ios, CONFIG);
        assert_eq!(
            out,
            ["interface Gi1/0/1", " description uplink", " shutdown"]
        );
        let (_, out) = run("show run | count interface", ios, CONFIG);
        assert_eq!(out, ["Count: 2 lines"]);
    }

    #[test]
    fn junos_keeps_its_display_on_the_device_and_matches_here() {
        let (sent, out) = run(
            "show configuration | display set | match \"description|host-name\" | count",
            Some(Family::Junos),
            "set system host-name SW1\nset interfaces ge-0/0/1 description uplink\nset snmp location lab\n",
        );
        assert_eq!(sent, "show configuration | display set");
        assert_eq!(out, ["Count: 2 lines"]);
        let (sent, out) = run(
            "show configuration | except snmp | last 1 | no-more",
            Some(Family::Junos),
            "a\nb\nsnmp\n",
        );
        assert_eq!(sent, "show configuration");
        assert_eq!(out, ["b"]);
    }

    #[test]
    fn a_form_only_the_device_applies_after_a_filter_is_refused() {
        let said = split(
            "show configuration | match x | display json",
            Some(Family::Junos),
        )
        .unwrap_err();
        assert!(
            said.contains("refused") && said.contains("| display json"),
            "{said}"
        );
        let said = split(
            "show interface | include up | json",
            Some(Family::CiscoNxOs),
        )
        .unwrap_err();
        assert!(said.contains("refused"), "{said}");
    }

    // The masking reads configuration as text. A configuration read in
    // XML or JSON names its communities and keys in a shape it does not
    // know, and `| trim` cuts off the words a secret is known by: each went
    // to the device and came back unmasked.
    #[test]
    fn a_configuration_read_in_a_form_the_masking_does_not_read_is_refused() {
        for (family, command) in [
            (Family::Junos, "show configuration snmp | display xml"),
            (Family::Junos, "show configuration | display json"),
            (Family::Junos, "show conf snmp | display json | match name"),
            (
                Family::Junos,
                "show configuration snmp | display set | trim 19",
            ),
            (Family::Junos, "show configuration snmp | trim 19"),
            (
                Family::Junos,
                "show configuration snmp | display set|trim 19",
            ),
            (Family::Junos, "show configuration snmp | utility x"),
            (Family::CiscoNxOs, "show running-config | json"),
            (Family::CiscoNxOs, "show run snmp | json-pretty"),
            (Family::CiscoNxOs, "show snmp community | json"),
            (Family::CiscoNxOs, "show startup-config | xml"),
            (Family::AristaEos, "show running-config | json"),
            (Family::AristaEos, "show snmp community | json"),
            (Family::AristaEos, "show running-config section snmp | json"),
            (Family::ArubaOsCx, "show running-config json"),
            (Family::ArubaOsCx, "show running-config | json"),
        ] {
            let said = split(command, Some(family)).expect_err(command);
            assert!(said.contains("refused"), "{command}: {said}");
        }
        // Text forms of the same reads, and structured forms of reads that
        // hold no configuration, still go.
        for (family, command, sent) in [
            (
                Family::Junos,
                "show configuration snmp | display set",
                "show configuration snmp | display set",
            ),
            (
                Family::Junos,
                "show interfaces | display xml",
                "show interfaces | display xml",
            ),
            (
                Family::CiscoNxOs,
                "show version | json",
                "show version | json",
            ),
            (
                Family::AristaEos,
                "show interfaces status | json",
                "show interfaces status | json",
            ),
        ] {
            let s = split(command, Some(family)).unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!(s.sent, sent);
        }
    }

    #[test]
    fn grep_takes_its_shared_options() {
        let text = "a1\nb\nc\na2\nd\n";
        let fam = Some(Family::AristaEos);
        assert_eq!(run("show x | grep -v a", fam, text).1, ["b", "c", "d"]);
        assert_eq!(run("show x | grep -c a", fam, text).1, ["2"]);
        assert_eq!(run("show x | grep -i A2", fam, text).1, ["a2"]);
        assert_eq!(
            run("show x | grep -n -A 1 a1", fam, text).1,
            ["1:a1", "2-b"]
        );
        assert_eq!(run("show x | grep -B1 a2", fam, text).1, ["c", "a2"]);
        assert_eq!(
            run("show x | grep -A1 a", fam, text).1,
            ["a1", "b", "--", "a2", "d"]
        );
        assert_eq!(run("show x | grep -m 1 a", fam, text).1, ["a1"]);
        assert_eq!(run("show x | grep -F a.", fam, "a.\nab\n").1, ["a."]);
        assert!(split("show x | grep -z a", fam).is_err());
        assert!(
            split("show x | grep -f a", fam).is_err(),
            "-f is FortiOS's alone"
        );
        assert!(split("show x | grep", fam).is_err());
        assert!(split("show x | include (", fam)
            .unwrap_err()
            .contains("pattern"));
    }

    #[test]
    fn fortios_grep_f_shows_the_blocks_around_a_match() {
        let text = "config system interface\n    edit \"port1\"\n        set ip 192.0.2.10 255.255.255.0\n        set description \"uplink\"\n    next\nend\n";
        let (sent, out) = run("show | grep -f uplink", Some(Family::FortiOs), text);
        assert_eq!(sent, "show");
        assert_eq!(
            out,
            [
                "config system interface",
                "    edit \"port1\"",
                "        set description \"uplink\" <---",
                "    next",
                "end"
            ]
        );
    }

    #[test]
    fn openwrt_greps_with_its_quotes_and_heads() {
        let text = "network.lan.ipaddr='192.0.2.1'\nnetwork.wan.proto='pppoe'\nnetwork.wan.device='eth0'\n";
        let (sent, out) = run("uci show network | grep 'wan.' | head -n 1", None, text);
        assert_eq!(sent, "uci show network");
        assert_eq!(out, ["network.wan.proto='pppoe'"]);
    }
}
