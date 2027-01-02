//! Nothing leaves for a client until it has been through here.
//!
//! Every tool's result, whatever the tool, and every error message: a
//! client hands what it receives to a model in somebody else's cloud, so a
//! secret that reaches it has left the building. Four layers, then a
//! check; a result that still looks as if it holds a secret is withheld,
//! not sent.
//!
//! 0. Private-key blocks, whole, before anything that works by the line.
//! 1. The backup scrub (`corelens_collect::scrub`): every vendor's
//!    password, secret, community, key and PSK lines, in any case; and
//!    OpenWrt's (`super::openwrt::scrub`), whose uci syntax none of those
//!    reads. Then the same lines typed with their keywords shortened
//!    (`snmp-s comm …`), as a device reads them.
//! 2. Every secret the unlocked vault holds, by value, wherever it occurs —
//!    in a banner, a description, a hostname somebody typed it into.
//! 3. Shapes no keyword announces: crypt hashes and the vendors' cipher
//!    texts, providers' API keys, bearer tokens, keys in URLs and headers.
//! 4. Where asked, the personal identifiers ([`personal`]).
//! 5. The check: the scrub's own `looks_clean`, and no vault secret left.
//!
//! A gate asked for tagged marks ([`Secrets::tagged`]) writes after each
//! mark a short tag that is the same for the same value and differs for
//! another (`<removed-by-corelens>#3fa9c1`), so that a reader can still
//! tell that both ends of a link hold the same key. The tag is a keyed
//! hash under a key made at random when the app starts, so it says
//! nothing of the value. Forms that are only an encoding of the value
//! (IOS type 7, Junos `$9$`) are read back to the value first: the same
//! key written with two different salts gets one tag.

use std::sync::OnceLock;

use regex::Regex;

pub const MARK: &str = "<removed-by-corelens>";

/// The vault's secrets, for this call only, and how the marks are
/// written. Zeroed when dropped, each copy as well.
#[derive(Default, Clone)]
pub struct Secrets {
    values: Vec<zeroize::Zeroizing<String>>,
    tagged: bool,
    personal: bool,
}

impl Secrets {
    pub fn new(mut values: Vec<String>) -> Secrets {
        values.retain(|v| !v.trim().is_empty());
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        values.dedup();
        Secrets {
            values: values.into_iter().map(zeroize::Zeroizing::new).collect(),
            tagged: false,
            personal: false,
        }
    }

    /// The secrets themselves, to be joined with others into a new set.
    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.values.iter().map(|s| s.as_str())
    }

    /// The same set, writing a tag after each mark: what is handed to a
    /// model, which may need to tell one removed value from another.
    pub fn tagged(mut self) -> Secrets {
        self.tagged = true;
        self
    }

    /// The same set, writing the mark alone: for text that is no device's
    /// (what a model or a person wrote), whose values a tag would let be
    /// compared with a device's, so that a guess could be confirmed.
    pub fn untagged(&self) -> Secrets {
        Secrets {
            tagged: false,
            ..self.clone()
        }
    }

    /// The same set, holding back personal identifiers as well, when `on`.
    pub fn holding_personal(mut self, on: bool) -> Secrets {
        self.personal = on;
        self
    }

    /// The mark written in place of `value`, found after `before`.
    fn mark(&self, before: &str, value: &str) -> String {
        if self.tagged {
            tagged_mark(before, value)
        } else {
            MARK.to_string()
        }
    }
}

/// A result that could not be made safe, and so is not sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Withheld;

// ------------------------------------------------------------------ tags

/// The key the tags are made with: random, made once per run, never kept.
fn tag_key() -> &'static [u8; 32] {
    static KEY: OnceLock<[u8; 32]> = OnceLock::new();
    KEY.get_or_init(|| {
        let mut k = [0u8; 32];
        getrandom::getrandom(&mut k).expect("the system's random source answers");
        k
    })
}

/// Six hex digits of a keyed hash of `value`, in the domain `kind`.
fn tag_of(kind: &str, value: &str) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(tag_key()).expect("any key length");
    mac.update(kind.as_bytes());
    mac.update(&[0]);
    mac.update(value.as_bytes());
    let out = mac.finalize().into_bytes();
    format!("{:02x}{:02x}{:02x}", out[0], out[1], out[2])
}

/// The mark for a secret `value` found after `before`, with its tag.
pub fn tagged_mark(before: &str, value: &str) -> String {
    let plain = plain_value(before, value);
    if plain.is_empty() {
        MARK.to_string()
    } else {
        format!("{MARK}#{}", tag_of("secret", &plain))
    }
}

/// The value a stored form stands for, where the form is only an encoding
/// of it; otherwise the value as written, without its quotes and the
/// words a configuration writes after it.
fn plain_value(before: &str, value: &str) -> String {
    let mut v = value.trim();
    for tail in ["## SECRET-DATA", ";", " encrypted"] {
        v = v.strip_suffix(tail).unwrap_or(v).trim_end();
    }
    // NTP writes the type after the key: `… md5 <key> 7`.
    if let Some(head) = v.strip_suffix(" 7") {
        if let Some(p) = cisco_type7(head.trim()) {
            return p;
        }
    }
    let v = v.trim_matches('"');
    if let Some(p) = v.starts_with("$9$").then(|| junos_9(v)).flatten() {
        return p;
    }
    let b = before.trim_end();
    if b.ends_with(" 7") || b == "7" {
        if let Some(p) = cisco_type7(v) {
            return p;
        }
    }
    v.to_string()
}

/// An IOS type 7 password read back: a reversible encoding, not a hash.
fn cisco_type7(s: &str) -> Option<String> {
    const XLAT: &[u8] = b"dsfd;kfoA,.iyewrkldJKDHSUBsgvca69834ncxv9873254k;fg87";
    if s.len() < 4 || !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let seed: usize = s[..2].parse().ok()?;
    if seed > 15 {
        return None;
    }
    let mut out = String::new();
    for (i, pair) in s.as_bytes()[2..].chunks(2).enumerate() {
        let b = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        let c = b ^ XLAT[(seed + i) % XLAT.len()];
        if !(0x20..0x7f).contains(&c) {
            return None;
        }
        out.push(c as char);
    }
    Some(out)
}

/// A Junos `$9$` secret read back: a reversible encoding, not a hash.
fn junos_9(s: &str) -> Option<String> {
    const FAMILY: [&str; 4] = [
        "QzF3n6/9CAtpu0O",
        "B1IREhcSyrleKvMW8LXx",
        "7N-dVbwsY2g4oaJZGUDj",
        "iHkq.mPf5T",
    ];
    const ENCODING: [&[u32]; 7] = [
        &[1, 4, 32],
        &[1, 16, 32],
        &[1, 8, 32],
        &[1, 64],
        &[1, 32],
        &[1, 4, 16, 128],
        &[1, 32, 64],
    ];
    let alpha: Vec<char> = FAMILY.concat().chars().collect();
    let index = |c: char| alpha.iter().position(|&a| a == c);
    let extra = |c: char| FAMILY.iter().position(|f| f.contains(c)).map(|x| 3 - x);
    let chars: Vec<char> = s.strip_prefix("$9$")?.chars().collect();
    let first = *chars.first()?;
    let mut at = 1 + extra(first)?;
    let mut prev = first;
    let mut out = String::new();
    while at < chars.len() {
        let decode = ENCODING[out.chars().count() % ENCODING.len()];
        let part = chars.get(at..at + decode.len())?;
        at += decode.len();
        let mut num: u32 = 0;
        for (i, &c) in part.iter().enumerate() {
            let gap = (index(c)? as i64 - index(prev)? as i64).rem_euclid(alpha.len() as i64) - 1;
            prev = c;
            num += u32::try_from(gap).ok()? * decode[i];
        }
        let c = char::from_u32(num % 256)?;
        if !(' '..='~').contains(&c) {
            return None;
        }
        out.push(c);
    }
    (!out.is_empty()).then_some(out)
}

// ---------------------------------------------------------------- shapes

/// The shapes of secrets that no keyword announces. Where a pattern has a
/// group `v`, only that part is the secret and the rest stays.
fn shapes() -> &'static [Regex] {
    static S: OnceLock<Vec<Regex>> = OnceLock::new();
    S.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a fixed regex");
        vec![
            r(r"\$(?:1|2[aby]?|5|6|7|8|9|14|y)\$[./A-Za-z0-9$=+-]{4,}"),
            // Comware's stored forms, and Huawei's cipher texts between
            // their fences.
            r(r"\$[ch]\$\d\$[A-Za-z0-9+/=_-]{8,}"),
            r(r"%\^%#\S+?%\^%#"),
            r(r"%\$%\$\S+?%\$%\$"),
            r(r"%@%@\S+?%@%@"),
            r(r"@%@%\S+?@%@%"),
            // FortiOS's encrypted values, wherever one is printed.
            r(r"\bENC (?P<v>[A-Za-z0-9+/=]{12,})"),
            r(r"sk-ant-[A-Za-z0-9_-]{8,}"),
            // OpenAI's keys: `sk-`, `sk-proj-`, `sk-svcacct-`, `sk-admin-`.
            r(r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}"),
            // Tokens other services issue, by their own prefixes.
            r(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}"),
            r(r"\bgithub_pat_[A-Za-z0-9_]{30,}"),
            r(r"\bAKIA[0-9A-Z]{16}\b"),
            r(r"\bxox[abposr]-[A-Za-z0-9-]{10,}"),
            r(r"\bAIza[0-9A-Za-z_-]{35}"),
            r(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}"),
            // A bearer token, and what an authorization or key header
            // carries.
            r(r"(?i)\bbearer\s+(?P<v>[A-Za-z0-9._~+/=-]{8,})"),
            r(r#"(?i)\b(?:proxy-)?authorization\s*[:=]\s*"?(?:(?:basic|digest|token|bearer)\s+)?(?P<v>[A-Za-z0-9._~+/=-]{8,})"#),
            r(r#"(?i)\b(?:x-api-key|api-key|apikey|x-auth-token|x-auth-key|x-cisco-meraki-api-key|x-pan-key|private-token)\s*[:=]\s*"?(?P<v>[^\s",;<>]{8,})"#),
            // A key, token or password in a URL's query or its user part.
            r(r#"(?i)[?&](?:key|api_?key|api-key|access_token|token|password|passwd|pwd|secret|client_secret|sig|signature|auth)=(?P<v>[^&\s"'<>#]+)"#),
            r(r#"(?i)\b[a-z][a-z0-9+.-]*://[^/\s:@"']+:(?P<v>[^@\s/"']+)@"#),
            // A secret's field in JSON.
            r(r#"(?i)"[\w .-]*(?:password|passwd|passphrase|passkey|secret|api[_-]?key|token|psk|private[_-]?key|shared[_-]?key|auth[_-]?key|reg[_-]?key|key[_-]?string|auth[_-]?pass|priv[_-]?pass|community)[\w .-]*"\s*:\s*"(?P<v>(?:[^"\\]|\\.)*)""#),
        ]
    })
}

/// `text` with every shape replaced by what `mark` writes for it.
fn replace_shapes(text: &str, mark: &dyn Fn(&str, &str) -> String) -> String {
    let mut out = text.to_string();
    for re in shapes() {
        let before = out.clone();
        out = re
            .replace_all(&before, |c: &regex::Captures| {
                let whole = c.get(0).expect("the match");
                let v = c.name("v").unwrap_or(whole);
                let value = v.as_str();
                // A community of routes (`65000:100`) is no secret.
                let routes = value.contains(':')
                    && value
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == ':' || c == ' ');
                if value.is_empty() || value.starts_with(MARK) || value.starts_with('<') || routes {
                    return whole.as_str().to_string();
                }
                format!(
                    "{}{}{}",
                    &before[whole.start()..v.start()],
                    mark(&before[..v.start()], value),
                    &before[v.end()..whole.end()]
                )
            })
            .into_owned();
    }
    out
}

/// The text with every private-key block removed: a whole one, from its
/// first line to its last or to the end of the text, and the end of one
/// whose beginning is not in the text (a page that starts inside it).
///
/// Done before any rule that works a line at a time. FortiOS writes a key's
/// first line after `set private-key "`, and a line rule that takes that
/// line leaves a block with no beginning to be found by. Each block is
/// replaced by one mark and as many line ends as it had, so what follows
/// it stays on the line it was on.
fn key_blocks(text: &str) -> String {
    static BLOCKS: OnceLock<[Regex; 2]> = OnceLock::new();
    let [whole, tail] = BLOCKS.get_or_init(|| {
        [
            Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----|\z)").expect("a fixed regex"),
            Regex::new(r"(?m)(?:^[ \t]*[A-Za-z0-9+/=]{16,}[ \t]*\r?\n)*^[^\n]*-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----").expect("a fixed regex"),
        ]
    });
    let marked = |c: &regex::Captures| format!("{MARK}{}", "\n".repeat(c[0].matches('\n').count()));
    let out = whole.replace_all(text, marked);
    tail.replace_all(&out, marked).into_owned()
}

fn word_bounded(text: &str, secret: &str, mark: &str) -> String {
    // A secret too short to replace everywhere without wrecking the text is
    // replaced where it stands alone. What stands beside it is looked at and
    // not taken, so two with one separator between them are both found.
    let alone = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in text.match_indices(secret) {
        let end = at + secret.len();
        if alone(text[..at].chars().next_back()) && alone(text[end..].chars().next()) {
            out.push_str(&text[from..at]);
            out.push_str(mark);
            from = end;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// The text with the shapes of secrets removed (keys, hashes, API keys) —
/// what the app's log is held to on top of the secrets it remembers.
pub fn shapes_only(text: &str) -> String {
    let out = corelens_discover::fortigate_ipsec::mask_sa_keys(&key_blocks(text));
    replace_shapes(&out, &|_, _| MARK.to_string())
}

/// A whole configuration made safe to quote from, line for line.
///
/// A tool that quotes a line of a configuration, or a page of one, removes
/// the secrets here first, from the whole text: the rules that know a
/// secret by its keyword begin at the start of a line, and a key block is
/// known by its first line. A line quoted after a label of the tool's own,
/// or a page cut out of the middle of a block, has neither. The lines stay
/// where they were, so a line number means the same before and after.
///
/// It is not the gate: what a tool returns still goes through [`gate`],
/// which also knows the vault's secrets and can withhold.
pub fn as_config(text: &str) -> String {
    let out = corelens_collect::scrub::scrub(&super::openwrt::scrub(&key_blocks(text)));
    shapes_only(&abbreviated(&out, &|_, _| MARK.to_string()))
}

// ----------------------------------------------------- keywords shortened

/// The keywords of the lines that set a secret on the platforms that take
/// a keyword shortened, each with the words that lead to it; `*` is any
/// one word (a user's name, a neighbour's address).
const SPELLED: &[&str] = &[
    "enable secret",
    "enable password",
    "username * secret",
    "username * password",
    "username * privilege * secret",
    "username * privilege * password",
    "snmp-server community",
    "snmp-server host",
    "snmp-server user",
    "tacacs-server key",
    "tacacs-server host",
    "radius-server key",
    "radius-server host",
    "crypto isakmp key",
    "ip ospf authentication-key",
    "ip ospf message-digest-key",
    "ntp authentication-key",
    "neighbor * password",
    "key-string",
    "authentication-key",
    "pre-shared-key",
    "password",
    "secret",
    "key",
];

/// Where `authentication` is a command in its own right rather than
/// `authentication-key` shortened: after the words `read` (spelled out),
/// followed by `following`. `ip ospf authentication message-digest` sets
/// a mode, where `ip ospf authentication-key` sets a key; an interface's
/// `authentication port-control auto` (802.1X) and IS-IS's
/// `authentication mode md5` set modes too. Anywhere else, and wherever
/// any word may stand (`ntp authentication 1 md5 KEY`, a user called
/// `authentication`), it is the keyword shortened, as the device reads it.
fn authentication_alone(read: &[String], following: Option<&str>) -> bool {
    // The words that follow each command, and that a device takes
    // shortened as well.
    const OSPF: &[&str] = &["message-digest", "null", "key-chain"];
    const ALONE: &[&str] = &[
        "port-control",
        "host-mode",
        "order",
        "priority",
        "periodic",
        "timer",
        "event",
        "open",
        "violation",
        "control-direction",
        "fallback",
        "linksec",
        "mode",
        "key-chain",
        "send-only",
        "message-digest",
        "null",
        "text",
        "md5",
    ];
    let known = |words: &[&str]| match following {
        None => true,
        Some(f) => {
            let f = f.to_ascii_lowercase();
            f.len() >= 2 && words.iter().any(|w| w.starts_with(f.as_str()))
        }
    };
    match read {
        [ip, ospf] if ip == "ip" && ospf == "ospf" => known(OSPF),
        [] => known(ALONE),
        _ => false,
    }
}

/// A line as the device reads it, for telling whether it sets a secret:
/// the keywords it leads with in lower case and spelled out, the way a
/// device takes `snmp-s comm` or `ENABLE SEC`; every other word, and the
/// value, as written. The spaces inside a quoted value are written as
/// `\u{1}`, so that a value such as `"made up key"` is one word to the rules
/// that know a secret by the word after its keyword.
pub(crate) fn as_read(line: &str) -> String {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                spans.push(s..i);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        spans.push(s..line.len());
    }
    let mut out = line[..spans.first().map_or(line.len(), |s| s.start)].to_string();
    let mut read: Vec<String> = Vec::new();
    let mut rest = line.len();
    for (n, span) in spans.iter().enumerate() {
        let typed = &line[span.clone()];
        let w = typed.to_ascii_lowercase();
        let depth = read.len();
        let next: Vec<&str> = SPELLED
            .iter()
            .filter_map(|k| {
                let k: Vec<&str> = k.split(' ').collect();
                (k.len() > depth
                    && k[..depth]
                        .iter()
                        .zip(&read)
                        .all(|(a, b)| *a == "*" || a == b))
                .then(|| k[depth])
            })
            .collect();
        let word = if next.contains(&w.as_str()) {
            w
        } else if w.len() >= 2
            && "authentication".starts_with(w.as_str())
            && next.contains(&"authentication-key")
            && authentication_alone(&read, spans.get(n + 1).map(|s| &line[s.clone()]))
        {
            // A command of its own that only begins like a keyword.
            rest = span.start;
            break;
        } else if let Some(k) = next
            .iter()
            .find(|k| **k != "*" && w.len() >= 2 && k.starts_with(w.as_str()))
        {
            k.to_string()
        } else if next.contains(&"*") {
            typed.to_string()
        } else {
            rest = span.start;
            break;
        };
        if !read.is_empty() {
            out.push(' ');
        }
        out.push_str(&word);
        read.push(word);
    }
    if rest < line.len() {
        if !read.is_empty() {
            out.push(' ');
        }
        out.push_str(&line[rest..]);
    }
    // The spaces of a quoted value.
    let mut quoted = false;
    out.chars()
        .map(|c| match c {
            '"' => {
                quoted = !quoted;
                c
            }
            ' ' if quoted => '\u{1}',
            c => c,
        })
        .collect()
}

/// One of the three lines IOS's `show ip ssh` begins with `Authentication`,
/// whole and exactly as Cisco's documentation prints them: the methods it
/// takes (`Authentication methods:publickey,keyboard-interactive,password`),
/// the public key algorithms (`Authentication Publickey
/// Algorithms:x509v3-ssh-rsa,ssh-rsa`), and the timeout and retries
/// (`Authentication timeout: 60 secs; Authentication retries: 3`). Read as
/// typed, the first word is `authentication-key` shortened; these hold no
/// value but those names and numbers. A line that only begins like one is
/// not one of them.
fn ssh_status_line(line: &str) -> bool {
    static RE: OnceLock<Vec<Regex>> = OnceLock::new();
    let rules = RE.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a fixed regex");
        vec![
            r(r"^Authentication methods:(?:publickey|keyboard-interactive|password)(?:,(?:publickey|keyboard-interactive|password))*\s*$"),
            r(r"^Authentication Publickey Algorithms:(?:x509v3-|ssh-|rsa-sha2-|ecdsa-sha2-)[a-z0-9.@-]+(?:,(?:x509v3-|ssh-|rsa-sha2-|ecdsa-sha2-)[a-z0-9.@-]+)*\s*$"),
            r(r"^Authentication timeout: \d+ secs; Authentication retries: \d+\s*$"),
        ]
    });
    let line = line.trim_end_matches('\r');
    rules.iter().any(|r| r.is_match(line))
}

/// `text` with the secrets of lines typed with shortened keywords taken
/// out, each value as it was written. A line only in another case, or
/// already marked, is the scrub's.
fn abbreviated(text: &str, mark: &dyn Fn(&str, &str) -> String) -> String {
    let squash = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    };
    text.split('\n')
        .map(|line| {
            if line.contains(MARK) || ssh_status_line(line) {
                return line.to_string();
            }
            let read = as_read(line);
            let read_plain = read.replace('\u{1}', " ");
            if squash(&read_plain) == squash(line) {
                return line.to_string();
            }
            let shown = corelens_collect::scrub::scrub(&read);
            if shown == read {
                return line.to_string();
            }
            let at = corelens_collect::scrub::taken_out(&read, &shown);
            // The value lies in the part of the line copied as it was
            // written, which ends the line read too.
            let tail = read.len() - at.start;
            let fits = tail <= line.len()
                && line.is_char_boundary(line.len() - tail)
                && line.is_char_boundary(line.len() - tail + at.len())
                && line[line.len() - tail..].len() >= at.len()
                && line[line.len() - tail..line.len() - tail + at.len()] == read_plain[at.clone()];
            if !fits {
                // Nothing tells where the value is: all after the first
                // word goes.
                let first = line.split_whitespace().next().unwrap_or("");
                let keep = line.len() - line.trim_start().len() + first.len();
                return format!("{} {MARK}", &line[..keep]);
            }
            let start = line.len() - tail;
            let end = start + at.len();
            format!(
                "{}{}{}",
                &line[..start],
                mark(&line[..start], &line[start..end]),
                &line[end..]
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ------------------------------------------------- personal identifiers

/// What stands where a personal identifier was, before its tag.
pub const PERSON: &str = "<person>";

/// Personal identifiers replaced by a placeholder that is the same for the
/// same person or device and differs for another (`<person>#3fa9c1`):
/// e-mail addresses, the user names 802.1X and RADIUS print, the host
/// names DHCP clients give and wireless clients are known by, and the
/// user's column of a table that binds a MAC or an address to a user.
///
/// A device's own name is not one, however it is printed (Meraki's
/// `deviceName`, an access point's or an interface's name in a table, a
/// neighbour's identity, a bare `hostname=`): only a host name a client
/// gave (a lease's `client-hostname`, a lease's `host-name=`, a lease
/// table's host name) is.
pub fn personal(text: &str) -> String {
    static RE: OnceLock<Vec<Regex>> = OnceLock::new();
    let rules = RE.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a fixed regex");
        vec![
            r(r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9-]+(?:\.[A-Z0-9-]+)*\.[A-Z]{2,}\b"),
            r(r"(?im)^\s*(?:user-?name|user name|client user-?name|client user name|eap identity|802\.1x user|client host-?name|client host name|dhcp host-?name|dhcp host name)\s*(?::|\.{2,}|=)\s*(?P<v>\S(?:.*\S)?)\s*$"),
            // Not `hostname=` or `identity=`: a neighbour list prints a
            // router's own name so, and a log a web site's.
            r(r#"(?i)(?:^|[\s,;{(])(?:user|username|user-name|user_name|login|client-hostname|host-name|host_name|dhcp-hostname)=(?P<v>"[^"]*"|[^\s,;"]+)"#),
            r(r#"(?i)\bclient-hostname\s+"(?P<v>[^"]+)""#),
            // Not `deviceName` or `identity`: Meraki names a network device
            // so, and RouterOS a neighbour.
            r(r#"(?i)"(?:user|username|userName|user_name|email|dhcpHostname|mdnsName|netbiosName|clientName|client_name|ownerName|owner)"\s*:\s*"(?P<v>[^"]+)""#),
            r(r"(?i)\blogin (?:ok|incorrect|failed):?\s*\[(?P<v>[^\]/]+)"),
            // A ping sweep's host as Corelens lists it: the name a host
            // answered with over NetBIOS, mDNS, LLMNR or reverse DNS. The
            // list keeps no word of which, so every such name is held.
            r(r"(?m)^- \S+ · name (?P<v>.+?)(?: · |$)"),
            // A connected device as Corelens lists it, named from DHCP,
            // DNS or NetBIOS/mDNS: a client's name. One named over LLDP or
            // CDP named itself as a network device does, and stays.
            r(r"(?m)^(?P<v>[^\n|]+?) \[(?:dhcp|dns|netbios/mdns)\] \| "),
        ]
    });
    let place = |value: &str| {
        let v = value.trim().trim_matches('"').to_ascii_lowercase();
        format!("{PERSON}#{}", tag_of("person", &v))
    };
    let mut out = person_columns(text, &place);
    for re in rules {
        let before = out.clone();
        out = re
            .replace_all(&before, |c: &regex::Captures| {
                let whole = c.get(0).expect("the match");
                let v = c.name("v").unwrap_or(whole);
                if v.as_str().starts_with(PERSON)
                    || v.as_str().trim_matches('"').starts_with(PERSON)
                {
                    return whole.as_str().to_string();
                }
                format!(
                    "{}{}{}",
                    &before[whole.start()..v.start()],
                    place(v.as_str()),
                    &before[v.end()..whole.end()]
                )
            })
            .into_owned();
    }
    out
}

/// A table that binds a MAC or an address to a person or a client's name:
/// its header names a MAC or IP column and a user's column, and the word
/// under that column in each row until a blank line is replaced.
///
/// A user's column is one titled for a user or a login; `Identity` only
/// where the table is 802.1X's; `Name` only beside a `Role` (a user
/// table); a host name only beside a lease's expiry or vendor class (a
/// DHCP lease table). A plain `Name` or `Identity` is as often a device's
/// own: an access point's, an interface's, a neighbour's.
fn person_columns(text: &str, place: &dyn Fn(&str) -> String) -> String {
    struct Head {
        column: Regex,
        binds: Regex,
        role: Regex,
        lease: Regex,
        dot1x: Regex,
    }
    static HEAD: OnceLock<Head> = OnceLock::new();
    let h = HEAD.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a fixed regex");
        Head {
            column: r(r"(?i)(?:^|\s{2,})(client user-?name|client user name|client user|user-?name|user name|user|login|name|host-?name|host name|identity)(?:\s{2,}|$)"),
            binds: r(r"(?i)(?:^|\s)(?:mac|mac[- ]address|ip|ip[- ]address)(?:\s|$)"),
            role: r(r"(?i)(?:^|\s)role(?:\s|$)"),
            lease: r(r"(?i)\b(?:expir\w*|lease\w*|vci)\b"),
            dot1x: r(r"(?i)dot1x|802\.1x|\beap\b|access-session|\bradius\b"),
        }
    });
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let mut i = 0;
    while i < lines.len() {
        let header = lines[i];
        let context = lines[i.saturating_sub(3)..=i].join("\n");
        let col = h
            .column
            .captures_iter(header)
            .filter_map(|c| c.get(1))
            .find(|c| match c.as_str().to_ascii_lowercase().as_str() {
                "name" => h.role.is_match(header),
                "identity" => h.dot1x.is_match(&context),
                "hostname" | "host-name" | "host name" => h.lease.is_match(header),
                _ => true,
            });
        // A header: columns two spaces apart, one of them a MAC or an
        // address, one a user's.
        let columns = header.trim().matches("  ").count() >= 2;
        let (Some(col), true) = (col, columns && h.binds.is_match(header)) else {
            i += 1;
            continue;
        };
        // The column runs from its title to the next title.
        let from = col.start();
        let to = header[col.end()..]
            .find(|c: char| !c.is_whitespace())
            .map_or(usize::MAX, |n| col.end() + n);
        let mut j = i + 1;
        while j < lines.len() && !lines[j].trim().is_empty() {
            let row = lines[j];
            if row
                .trim()
                .chars()
                .all(|c| matches!(c, '-' | '=' | ' ' | '+' | '|'))
            {
                j += 1;
                continue;
            }
            let mut at = 0;
            let token = row
                .split_whitespace()
                .map(|w| {
                    let start = row[at..].find(w).map_or(at, |n| at + n);
                    at = start + w.len();
                    (start, w)
                })
                .find(|(start, _)| *start + 2 >= from && *start < to);
            // Not one already replaced: a text cleaned twice names each
            // person by the same placeholder both times.
            if let Some((start, w)) = token.filter(|(_, w)| !w.starts_with(PERSON)) {
                out[j] = format!("{}{}{}", &row[..start], place(w), &row[start + w.len()..]);
            }
            j += 1;
        }
        i = j;
    }
    out.join("\n")
}

// ------------------------------------------------------------------ diffs

/// Where a diff has marked a line with `+` or `-` in front of it, at the
/// start of the line or after its indent: `(line, column, mark)` of each,
/// and the text with each mark a space, so that the rules that know a
/// secret by the keyword starting its line, and the check after them, read
/// the line as the configuration line it is. A sign that a second one
/// follows (`---`, `-----BEGIN`, `+++`) is no mark.
fn unmarked(text: &str) -> (String, Vec<(usize, usize, char)>) {
    let mut marks = Vec::new();
    let mut out = String::with_capacity(text.len());
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let at = line.len() - line.trim_start_matches([' ', '\t']).len();
        let mut rest = line[at..].chars();
        match (rest.next(), rest.next()) {
            (Some(m @ ('+' | '-')), Some(next)) if next != '+' && next != '-' => {
                marks.push((n, at, m));
                out.push_str(&line[..at]);
                out.push(' ');
                out.push_str(&line[at + 1..]);
            }
            _ => out.push_str(line),
        }
    }
    (out, marks)
}

/// The marks [`unmarked`] took out, put back where the line still begins
/// as it did; a line the gate replaced from its start keeps none.
fn remarked(text: &str, original: &str, marks: &[(usize, usize, char)]) -> String {
    if marks.is_empty() {
        return text.to_string();
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let before: Vec<&str> = original.split('\n').collect();
    if lines.len() != before.len() {
        return text.to_string();
    }
    for &(n, at, m) in marks {
        let line = &mut lines[n];
        if line.as_bytes().get(at) == Some(&b' ') && line.get(..at) == before[n].get(..at) {
            line.replace_range(at..at + 1, &m.to_string());
        }
    }
    lines.join("\n")
}

/// The text with every secret removed, or [`Withheld`].
pub fn gate(text: &str, secrets: &Secrets) -> Result<String, Withheld> {
    let out = cleaned(text, secrets);
    if still_holds(&out, secrets) {
        return Err(Withheld);
    }
    Ok(out)
}

/// The lines of `text` with every secret removed, found as [`gate`] finds
/// them, with the whole text in view: a community that only the block
/// around it names is found as well. Where [`gate`] would withhold the
/// whole text, only the lines that still look as if they hold a secret
/// are held back here, each becoming the mark alone.
pub fn gate_keeping_lines(text: &str, secrets: &Secrets) -> Vec<String> {
    cleaned(text, secrets)
        .lines()
        .map(|l| {
            if still_holds(l, secrets) {
                MARK.to_string()
            } else {
                l.to_string()
            }
        })
        .collect()
}

/// `text` with what [`gate`] removes taken out, in the same order, and no
/// judgement of what is left: for a caller that puts its own text around
/// the lines and passes them through the gate after.
pub fn without_secrets(text: &str, secrets: &Secrets) -> String {
    cleaned(text, secrets)
}

/// A vault secret as JSON writes it, where that differs: with a quote or a
/// backslash in it, the value itself is nowhere in the encoded text.
fn in_json(secret: &str) -> Option<String> {
    let encoded = serde_json::to_string(secret).ok()?;
    let inner = encoded[1..encoded.len() - 1].to_string();
    (inner != secret).then_some(inner)
}

/// Whether text already cleaned still holds one of the vault's secrets or
/// looks as if it holds a secret.
fn still_holds(out: &str, secrets: &Secrets) -> bool {
    let survivor = secrets.values.iter().any(|s| {
        s.chars().count() >= 4
            && (out.contains(s.as_str()) || in_json(s).is_some_and(|j| out.contains(&j)))
    });
    let plain = unmarked(out).0;
    survivor || !corelens_collect::scrub::looks_clean(&plain) || secret_data_unmasked(&plain)
}

/// Whether a line Junos writes `## SECRET-DATA` on holds anything but a
/// mark before it: the value it says is secret, still there, cut from the
/// keyword that tells what it is.
fn secret_data_unmasked(text: &str) -> bool {
    text.lines().any(|l| {
        let Some((before, _)) = l.split_once("## SECRET-DATA") else {
            return false;
        };
        let last = before
            .trim_end()
            .trim_end_matches(';')
            .split_whitespace()
            .last()
            .unwrap_or("")
            .trim_matches('"');
        !MARKS.iter().any(|m| last.starts_with(m))
    })
}

/// Every layer of [`gate`] but its check.
fn cleaned(text: &str, secrets: &Secrets) -> String {
    let mark = |before: &str, value: &str| secrets.mark(before, value);
    let (plain, marks) = unmarked(text);
    let scrubbed =
        corelens_collect::scrub::scrub_with(&super::openwrt::scrub(&key_blocks(&plain)), &mark);
    let scrubbed = abbreviated(&scrubbed, &mark);
    // The vault's secrets are looked for with the marks back, so that one
    // beginning with the sign a mark is made of is found whole.
    let mut out = remarked(&scrubbed, &plain, &marks);
    for secret in &secrets.values {
        let s = secret.as_str();
        let m = secrets.mark("", s);
        out = if s.chars().count() >= 4 {
            out.replace(s, &m)
        } else {
            word_bounded(&out, s, &m)
        };
        if let Some(j) = in_json(s).filter(|_| s.chars().count() >= 4) {
            out = out.replace(&j, &m);
        }
    }
    out = replace_shapes(&out, &mark);
    if secrets.personal {
        out = personal(&out);
    }
    out
}

/// One part of a large result, made safe on its own.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Section {
    pub label: String,
    /// The section's text with its secrets removed, or, when it was
    /// withheld, the sentence that says so in its place.
    pub text: String,
    pub withheld: bool,
}

/// A large result's parts, each made safe before the result is assembled.
///
/// A tool that puts several blocks of multi-line text into one result (a
/// diff, an as-built, an excerpt of a terminal) calls this with each block
/// and its label before it encodes anything. Two reasons:
///
/// - Once a block is a JSON string its line ends are `\n` escapes, and the
///   rules that know a secret by the keyword at the start of its line no
///   longer find it. So each block goes through [`gate`] while it still has
///   its lines. Not through [`as_config`] first: that removes the shapes of
///   hashes and keys before [`gate`] removes the vault's values, and a
///   value with such a shape inside it would then no longer be found, and
///   what stood before the shape would go out.
/// - [`gate`] withholds what it cannot make safe. Over the whole result one
///   leftover hash would withhold all of it; here it withholds only the
///   block it is in, which reads
///   `withheld: <label> held something that looks like a secret`, and the
///   others go out.
///
/// The assembled result still goes through [`gate`] on its way out.
pub fn gate_sections(sections: &[(&str, &str)], secrets: &Secrets) -> Vec<Section> {
    sections
        .iter()
        .map(|&(label, text)| match gate(text, secrets) {
            Ok(text) => Section {
                label: label.to_string(),
                text,
                withheld: false,
            },
            Err(Withheld) => Section {
                label: label.to_string(),
                text: format!("withheld: {label} held something that looks like a secret"),
                withheld: true,
            },
        })
        .collect()
}

/// Lines typed one at a time, each through the gate, with every private-key
/// block found across all of them first.
///
/// A key typed as configuration lines comes one line to an entry, and a
/// line of its body alone looks like nothing a rule knows: the block is
/// found only where its first or last line is in the same text. Each line
/// of a block becomes the mark (or keeps what stood before the block began
/// on its first line); every other line is gated on its own, and a line
/// that cannot be made safe is [`Withheld`].
pub fn gate_lines<S: AsRef<str>>(lines: &[S], secrets: &Secrets) -> Vec<Result<String, Withheld>> {
    match keyed(lines) {
        // Cleaned together first: a FortiGate's community is known only by
        // the `config` line above it.
        Some(parts) => {
            let together = cleaned(&parts.join("\n"), secrets);
            let lines: Vec<&str> = together.split('\n').collect();
            if lines.len() == parts.len() {
                lines.iter().map(|p| gate(p, secrets)).collect()
            } else {
                parts.iter().map(|p| gate(p, secrets)).collect()
            }
        }
        // A line holding a line end of its own cannot be lined up again;
        // each is then gated as it stands, which still finds a whole block
        // in one.
        None => lines.iter().map(|l| gate(l.as_ref(), secrets)).collect(),
    }
}

/// The last of `lines` with every private-key block across all of them
/// taken out, and nothing else: a command read with those typed before it,
/// before it goes through the gate with the rest of its record.
pub fn last_line_without_keys<S: AsRef<str>>(lines: &[S]) -> String {
    keyed(lines)
        .and_then(|mut p| p.pop())
        .unwrap_or_else(|| key_blocks(lines.last().map(AsRef::as_ref).unwrap_or_default()))
}

/// `lines` with every private-key block across them taken out, a line of
/// a block left as the mark; `None` where a line holds a line end itself.
fn keyed<S: AsRef<str>>(lines: &[S]) -> Option<Vec<String>> {
    let joined = lines
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join("\n");
    let keyed = key_blocks(&joined);
    let parts: Vec<&str> = keyed.split('\n').collect();
    if parts.len() != lines.len() {
        return None;
    }
    Some(
        lines
            .iter()
            .zip(parts)
            .map(|(line, part)| {
                // A line inside a block is left empty; it is shown as the mark.
                if part.trim().is_empty() && !line.as_ref().trim().is_empty() {
                    MARK.to_string()
                } else {
                    part.to_string()
                }
            })
            .collect(),
    )
}

/// The marks text is left with where a secret was taken out: the gate's,
/// the gate's inside XML (escaped, so the reply is still XML), and the one
/// a provider's key is shown as.
pub const MARKS: [&str; 3] = [MARK, "&lt;removed-by-corelens&gt;", "<redacted>"];

/// `text` cut to its first `max` characters, never inside a mark: a mark
/// the cut would split is left out whole.
///
/// A cut belongs after the redaction, never before it: a secret cut in two
/// is no longer the value or the shape the redaction knows it by, and its
/// first part would go out.
pub fn cut(text: &str, max: usize) -> String {
    let Some((mut end, _)) = text.char_indices().nth(max) else {
        return text.to_string();
    };
    for mark in MARKS {
        if let Some((at, _)) = text
            .match_indices(mark)
            .find(|(at, _)| *at < end && end < at + mark.len())
        {
            end = at;
        }
    }
    text[..end].to_string()
}

/// `text` cut to its last `max` characters, never inside a mark: a mark
/// the cut would split is left out whole.
pub fn cut_tail(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let mut start = text
        .char_indices()
        .nth(count - max)
        .map_or(text.len(), |(at, _)| at);
    for mark in MARKS {
        if let Some((at, _)) = text
            .match_indices(mark)
            .find(|(at, _)| *at < start && start < at + mark.len())
        {
            start = at + mark.len();
        }
    }
    text[start..].to_string()
}

/// What the client is told when a result was withheld.
pub const WITHHELD: &str = "This result was withheld: after removing passwords, keys and community strings it still looked \
as if it contained one, so it was not sent. The engineer can see it in Corelens. Ask for something narrower \
(a pipe filter, a line range, a different command).";

#[cfg(test)]
#[path = "redact_canary.rs"]
mod canary;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_secret_is_found_twice_with_one_separator_between() {
        let s = Secrets::new(vec!["ab1".into()]);
        for t in ["ab1 ab1", "ab1/ab1", "x ab1 ab1 ab1 y", "ab1"] {
            assert!(!gate(t, &s).unwrap().contains("ab1"), "{t}");
        }
        assert_eq!(gate("cab1 ab12", &s).unwrap(), "cab1 ab12");
    }

    // A text is cleaned more than once on its way out (whole, before it is
    // cut into parts, and each part again when it is sent): a person keeps
    // one placeholder through all of it, in a table's column as on a line.
    #[test]
    fn personal_identifiers_held_back_twice_keep_the_same_placeholder() {
        let table =
            "IP               MAC                Name               Role       Age(d:h:m)\n\
---------------  -----------------  -----------------  ---------  ----------\n\
192.0.2.160      00:11:22:33:44:bb  canary-user-dlee   employee   00:01:02\n\
192.0.2.161      00:11:22:33:44:bc  canary-user-ekim   guest      00:00:09\n\
\n\
            User-Name:  canary-user-dlee\n\
- 192.0.2.170 · name canary-user-dlee · MAC 00:11:22:33:55:01\n\
canary-user-dlee [dhcp] | 192.0.2.172 | 00:11:22:33:55:03\n";
        let once = personal(table);
        assert!(!once.contains("canary-user"), "{once}");
        assert_eq!(personal(&once), once, "cleaned twice, it changed");
        // One person, one placeholder, wherever named.
        let place = &once[once.find(PERSON).unwrap()..];
        let place = &place[..place.find(' ').unwrap()];
        assert_eq!(once.matches(place).count(), 4, "{once}");
    }

    // Junos writes `## SECRET-DATA` after every value it keeps secret. A
    // line cut short before the value's keyword (by `| trim` on the
    // device, or by a reply split across reads) still carries the comment
    // while the value before it is no longer known for what it is.
    #[test]
    fn a_line_junos_calls_secret_is_unclean_until_its_value_is_masked() {
        let s = Secrets::default().tagged();
        for cut in [
            "fixtureABCdef\"; ## SECRET-DATA",
            "   fixtureABCdef\"; ## SECRET-DATA",
            "fixture-comm-77 ## SECRET-DATA",
        ] {
            assert!(gate(cut, &s).is_err(), "{cut}");
            assert_eq!(gate_keeping_lines(cut, &s), [MARK], "{cut}");
        }
        // The value masked, the comment kept: clean.
        let whole = "    192.0.2.40 secret \"$9$fixtureABCdefGHIjkl\"; ## SECRET-DATA\n    pre-shared-key ascii-text \"$9$fixtureABCdefGHIjkl\" ## SECRET-DATA\n";
        let out = gate(whole, &s).expect("masked, not withheld");
        assert!(!out.contains("fixtureABC") && out.contains(MARK), "{out}");
    }

    /// `diagnose vpn tunnel list`, which the assistant may run on a
    /// FortiGate, prints each established SA's keys after `key=`. What the
    /// gate passes (to the client, the activity list and the ledger), and
    /// what the app's log is held to, carry none of them; the tunnel, its
    /// selectors and its counters stay.
    #[test]
    fn no_ipsec_sa_key_passes_the_gate_or_reaches_the_log() {
        let list = include_str!(
            "../../../crates/corelens-discover/fixtures/fortigate_site/diagnose_vpn_tunnel_list.txt"
        );
        let keys = [
            "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
            "00112233445566778899aabbccddeeff00112233",
            "fedcba98765432100123456789abcdef",
            "ffeeddccbbaa99887766554433221100",
        ];
        let reply = format!(
            "FGT (192.0.2.1) · FortiOS · `diagnose vpn tunnel list`\nOutput (31 lines):\n{list}"
        );
        let passed = gate(&reply, &Secrets::default()).expect("made safe, not withheld");
        let logged = shapes_only(&reply);
        for text in [&passed, &logged, &as_config(list)] {
            for key in keys {
                assert!(!text.contains(key), "{key} survived:\n{text}");
            }
        }
        for kept in [
            "enc: spi=4d3c2b1a esp=aes key=32",
            "  src: 0:192.0.2.0-192.0.2.255:0",
            "stat: rxp=12 txp=12 rxb=1008 txb=1008",
        ] {
            assert!(passed.contains(kept), "{kept} was lost:\n{passed}");
        }
    }

    #[test]
    fn a_cut_never_splits_a_mark_at_either_end() {
        let text = format!("abc{MARK}def<redacted>gh");
        let len = text.chars().count();
        for max in 0..=len + 2 {
            let head = cut(&text, max);
            let tail = cut_tail(&text, max);
            assert!(
                head.chars().count() <= max && tail.chars().count() <= max,
                "{max}: {head:?} {tail:?}"
            );
            assert!(text.starts_with(&head) && text.ends_with(&tail));
            for part in [&head, &tail] {
                let left = part.replace(MARK, "").replace("<redacted>", "");
                assert!(
                    !left.contains('<') && !left.contains('>'),
                    "{max}: a part of a mark in {part:?}"
                );
            }
        }
        assert_eq!(cut(&text, 5), "abc");
        assert_eq!(cut(&text, 3 + MARK.len()), format!("abc{MARK}"));
        assert_eq!(cut_tail(&text, 4), "gh");
        assert_eq!(cut(&text, len), text);
        assert_eq!(cut("é€ü", 2), "é€", "by characters, not bytes");
    }

    /// The mark as the gate leaves it inside XML, escaped so the reply is
    /// still XML: a cut never splits it either.
    #[test]
    fn a_cut_never_splits_the_mark_written_inside_xml() {
        let clean = gate(
            "<pre-shared-key>fixture-psk-value-0006</pre-shared-key> after",
            &Secrets::default(),
        )
        .expect("made safe");
        let escaped = "&lt;removed-by-corelens&gt;";
        assert!(clean.contains(escaped), "{clean}");
        let text = format!("abc{clean}");
        let at = text.find(escaped).unwrap();
        for max in at..=at + escaped.len() {
            for part in [cut(&text, max), cut_tail(&text, text.chars().count() - max)] {
                let left = part.replace(escaped, "");
                assert!(
                    !left.contains("&lt;")
                        && !left.contains("&l")
                        && !left.contains("corelens&gt")
                        && !left.contains("rem")
                        && !left.ends_with('&'),
                    "{max}: a part of a mark in {part:?}"
                );
            }
        }
    }

    fn secrets() -> Secrets {
        Secrets::new(vec![
            "fixture-pass-0001".into(),
            "fixture-enable-0002".into(),
            "fixture-community-3".into(),
            "xyz".into(),
        ])
    }

    #[test]
    fn configuration_secrets_are_removed_by_keyword() {
        let config = "hostname SW1\nenable secret 9 $9$abcdefghijklmnop\nusername admin privilege 15 secret 5 $1$salt$fakehashfakehash\nsnmp-server community fixture-ro-community RO\nline vty 0 4\n password 7 0822455D0A16\n";
        let out = gate(config, &Secrets::default()).unwrap();
        assert!(out.contains("hostname SW1"));
        for gone in ["$9$abc", "$1$salt", "fixture-ro-community", "0822455D0A16"] {
            assert!(!out.contains(gone), "{gone} survived:\n{out}");
        }
    }

    #[test]
    fn a_vault_secret_is_removed_wherever_it_stands() {
        let text = "banner motd ^ call 555 if fixture-pass-0001 fails ^\ninterface Gi1/0/2\n description fixture-community-3 printer\n hostxyz1 xyz\n";
        let out = gate(text, &secrets()).unwrap();
        assert!(
            !out.contains("fixture-pass-0001") && !out.contains("fixture-community-3"),
            "{out}"
        );
        assert!(
            out.contains("hostxyz1"),
            "a short secret is not cut out of a longer word: {out}"
        );
        assert!(
            out.contains(&format!(" {MARK}\n")),
            "a short secret standing alone is: {out}"
        );
    }

    #[test]
    fn shapes_without_a_keyword_are_removed() {
        let text = "crypto key\n-----BEGIN RSA PRIVATE KEY-----\nMIIEfixturefixturefixture\n-----END RSA PRIVATE KEY-----\nnote $6$saltsalt$hashhashhash and sk-ant-api03-FIXTUREFIXTURE end\n";
        let out = gate(text, &Secrets::default()).unwrap();
        assert!(
            !out.contains("MIIE") && !out.contains("$6$") && !out.contains("sk-ant-api03"),
            "{out}"
        );
        assert!(out.contains("end"));
    }

    // A password or a key whose keyword is not the first word of its line,
    // with a type digit and the value after it: the keyword rules begin at
    // the start of a line, and the one that does not wants a single word
    // after the keyword.
    #[test]
    fn a_secret_after_a_keyword_in_the_middle_of_a_line_is_removed() {
        let config = "interface Dialer1\n ppp chap password 0 fixture-ppp-0001\n ppp pap sent-username u1 password 7 0822455D0A16FIXTURE\n isis password fixture-isis-0004 level-2\nwlan corp 1 corp\n security wpa psk set-key ascii 0 fixture-wifi-0002\naaa server radius dynamic-author\n server-key 0 fixture-coa-0005\ncrypto isakmp key 0 fixture-psk-0006 address 192.0.2.99\nip ftp password 7 0822455D0A16FIXTFTP\n";
        let out = gate(config, &Secrets::default()).unwrap();
        for gone in [
            "fixture-ppp-0001",
            "0822455D0A16FIXTURE",
            "fixture-isis-0004",
            "fixture-wifi-0002",
            "fixture-coa-0005",
            "fixture-psk-0006",
            "0822455D0A16FIXTFTP",
        ] {
            assert!(!out.contains(gone), "{gone} survived:\n{out}");
        }
        // What is not a secret stays: the keyword and its type, and what
        // follows the value.
        assert!(
            out.contains("ppp chap password 0")
                && out.contains("level-2")
                && out.contains("address 192.0.2.99"),
            "{out}"
        );
    }

    // What a show command prints of a key or a community has no keyword a
    // configuration rule knows.
    #[test]
    fn keys_and_communities_a_show_command_prints_are_removed() {
        let out = gate("Key-chain OSPF:\n    key 1 -- text \"fixture-chain-0003\"\n        accept lifetime (always valid) - (always valid) [valid now]\n", &Secrets::default()).unwrap();
        assert!(
            !out.contains("fixture-chain-0003") && out.contains("accept lifetime"),
            "{out}"
        );
        let out = gate("Community name: fixture-comm-0007\nCommunity Index: fixture-comm-0007\nCommunity SecurityName: fixture-comm-0007\nstorage-type: nonvolatile\n", &Secrets::default()).unwrap();
        assert!(
            !out.contains("fixture-comm-0007") && out.contains("storage-type"),
            "{out}"
        );
    }

    // `show ip ssh` prints three lines that begin with `Authentication`,
    // which a device would also read as `authentication-key` shortened:
    // each was masked whole, and they hold no secret. A key typed so is
    // still one.
    #[test]
    fn show_ip_ssh_s_authentication_lines_are_not_secrets() {
        let reply = "SSH Enabled - version 2.0\nAuthentication methods:publickey,keyboard-interactive,password\nAuthentication Publickey Algorithms:x509v3-ssh-rsa,ssh-rsa\nHostkey Algorithms:x509v3-ssh-rsa,ssh-rsa\nAuthentication timeout: 60 secs; Authentication retries: 3\nMinimum expected Diffie Hellman key size : 2048 bits\n";
        let out = gate(reply, &Secrets::default()).unwrap();
        for line in [
            "Authentication methods:publickey,keyboard-interactive,password",
            "Authentication Publickey Algorithms:x509v3-ssh-rsa,ssh-rsa",
            "Authentication timeout: 60 secs; Authentication retries: 3",
        ] {
            assert!(out.contains(line), "{line} in {out}");
        }
        assert_eq!(as_config(reply), reply);
        // What only looks like them is still taken out.
        for secret in [
            "authentication fixture-auth-0011\n",
            " authentication methods:fixture-auth-0012\n",
            "authentication timeout: fixture-auth-0013\n",
            "Authentication Publickey fixture-auth-0014\n",
        ] {
            let out = gate(secret, &Secrets::default()).unwrap();
            assert!(!out.contains("fixture-auth-"), "{secret:?} gave {out:?}");
        }
    }

    // The check read `level` as the secret of `enable secret level 5 5 …`
    // after the scrub had removed the hash, and the whole configuration was
    // withheld for it, every time.
    #[test]
    fn an_enable_secret_for_a_level_does_not_withhold_the_configuration() {
        let out = gate("hostname SW1\nenable secret level 5 5 $1$fixt$fixturefixturefixturefi\ninterface Vlan10\n", &Secrets::default());
        let out = out.expect("not withheld");
        assert!(
            !out.contains("$1$fixt") && out.contains("interface Vlan10"),
            "{out}"
        );
    }

    // FortiOS writes a key with its first line after `set private-key "`.
    // The line rule took that line, the block rule then found no beginning,
    // and the body and the last line went out as they stood.
    #[test]
    fn a_private_key_that_begins_in_the_middle_of_a_line_is_removed_whole() {
        let text = "config vpn certificate local\n    edit \"fixture\"\n        set password ENC fixtureblob==\n        set private-key \"-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIFfixturefixturefixturefixture\nfixturefixturefixturefixture==\n-----END ENCRYPTED PRIVATE KEY-----\"\n    next\nend\n";
        let out = gate(text, &Secrets::default()).unwrap();
        assert!(
            !out.contains("MIIFfixture")
                && !out.contains("fixturefixture")
                && !out.contains("END ENCRYPTED PRIVATE KEY"),
            "{out}"
        );
        assert!(
            out.contains("edit \"fixture\"") && out.contains("next"),
            "{out}"
        );
    }

    // And the end of one whose beginning is not in what was asked for: a
    // page of a configuration that starts inside the block.
    #[test]
    fn the_end_of_a_private_key_without_its_beginning_is_removed() {
        let text = "MIIFfixturefixturefixturefixture\nfixturefixturefixturefixture==\n-----END RSA PRIVATE KEY-----\nhostname SW1\n";
        let out = gate(text, &Secrets::default()).unwrap();
        assert!(
            !out.contains("MIIFfixture") && !out.contains("fixturefixture=="),
            "{out}"
        );
        assert!(out.contains("hostname SW1"), "{out}");
    }

    // A configuration quoted from by line keeps its lines where they were.
    #[test]
    fn a_configuration_made_safe_to_quote_keeps_its_line_numbers() {
        let text = "hostname FW1\n set private-key \"-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIFfixturefixturefixturefixture\n-----END ENCRYPTED PRIVATE KEY-----\"\nsnmp-server community fixture-ro-0001 RO\nend\n";
        let out = as_config(text);
        assert_eq!(out.lines().count(), text.lines().count(), "{out}");
        assert_eq!(
            out.lines().nth(4),
            Some(&*format!("snmp-server community {MARK} RO"))
        );
        assert!(
            !out.contains("MIIFfixture") && !out.contains("fixture-ro-0001"),
            "{out}"
        );
    }

    // A key typed as change lines: its body lines, each alone, are found
    // through the lines around them, and each line stays where it was.
    #[test]
    fn a_key_block_across_lines_typed_one_at_a_time_is_removed_from_each() {
        let lines = [
            "crypto key import rsa K pem terminal",
            "-----BEGIN RSA PRIVATE KEY-----",
            "MIIEfixturefixturefixturefixture",
            "fixturefixturefixturefixture==",
            "-----END RSA PRIVATE KEY-----",
            "quit",
        ];
        for l in &lines[2..4] {
            assert_eq!(
                gate(l, &Secrets::default()).as_deref(),
                Ok(*l),
                "alone, a line of the body is nothing the gate knows"
            );
        }
        let out: Vec<String> = gate_lines(&lines, &Secrets::default())
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            out,
            [
                "crypto key import rsa K pem terminal",
                MARK,
                MARK,
                MARK,
                MARK,
                "quit"
            ]
        );
        for (k, l) in out.iter().enumerate() {
            assert_eq!(
                &last_line_without_keys(&lines[..=k]),
                l,
                "line {k} read with those before it"
            );
        }
        let forti = [
            "set private-key \"-----BEGIN ENCRYPTED PRIVATE KEY-----",
            "MIIFfixturefixturefixturefixture",
            "-----END ENCRYPTED PRIVATE KEY-----\"",
            "next",
        ];
        let out: Vec<String> = gate_lines(&forti, &Secrets::default())
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert!(
            out[0].starts_with("set private-key")
                && out[0].contains(MARK)
                && !out[0].contains("BEGIN"),
            "{out:?}"
        );
        assert_eq!(
            out[1..],
            [MARK.to_string(), "\"".to_string(), "next".to_string()]
        );
        let mixed = gate_lines(
            &[
                "snmp-server community fixture-ro-0001 RO",
                "note $9$ab",
                "hostname SW1",
            ],
            &Secrets::default(),
        );
        assert_eq!(
            mixed,
            [
                Ok(format!("snmp-server community {MARK} RO")),
                Err(Withheld),
                Ok("hostname SW1".to_string())
            ]
        );
    }

    fn json_of(sections: &[Section]) -> String {
        serde_json::to_string(&serde_json::json!({ "sections": sections })).unwrap()
    }

    // Encoded as JSON, a section's lines become one string whose line ends
    // are `\n` escapes, and the rules that know a secret by the keyword at
    // the start of its line no longer find it.
    #[test]
    fn a_keyword_secret_in_a_section_is_removed_before_it_is_encoded() {
        let config = "hostname SW1\nsnmp-server community fixture-ro-0009 RO\ninterface Vlan10\n";
        let encoded_first =
            serde_json::to_string(&serde_json::json!({ "config": config })).unwrap();
        let gated =
            gate(&encoded_first, &Secrets::default()).expect("the check does not see it either");
        assert!(
            gated.contains("fixture-ro-0009"),
            "the case this guards against no longer happens: {gated}"
        );

        let sections = gate_sections(&[("running-config of SW1", config)], &Secrets::default());
        assert_eq!(sections.len(), 1);
        assert!(!sections[0].withheld);
        let json = json_of(&sections);
        assert!(!json.contains("fixture-ro-0009"), "{json}");
        assert!(
            json.contains("hostname SW1")
                && json.contains("interface Vlan10")
                && json.contains(MARK),
            "{json}"
        );
        assert_eq!(
            gate(&json, &Secrets::default()).as_deref(),
            Ok(json.as_str())
        );
    }

    #[test]
    fn a_vault_value_in_a_section_is_removed() {
        let sections = gate_sections(
            &[(
                "interfaces",
                "interface Gi1/0/2\n description fixture-pass-0001 uplink\n",
            )],
            &secrets(),
        );
        assert!(!sections[0].withheld);
        assert!(
            !sections[0].text.contains("fixture-pass-0001") && sections[0].text.contains("uplink"),
            "{}",
            sections[0].text
        );
        let json = json_of(&sections);
        assert_eq!(gate(&json, &secrets()).as_deref(), Ok(json.as_str()));
    }

    // A vault value with a hash's or an API key's shape inside it is
    // removed whole: were the shape removed first, the value would no
    // longer be found and what came before the shape would go out.
    #[test]
    fn a_vault_value_holding_a_secret_shape_is_removed_whole_in_a_section() {
        let vault = Secrets::new(vec![
            "fixtureprefix$1$fixture0001".into(),
            "fixturelead-sk-proj-FIXTUREFIXTUREFIXTURE0002".into(),
        ]);
        let text = "interface Gi1/0/2\n description fixtureprefix$1$fixture0001\n description fixturelead-sk-proj-FIXTUREFIXTUREFIXTURE0002\n";
        let sections = gate_sections(&[("interfaces", text)], &vault);
        assert!(!sections[0].withheld);
        let out = &sections[0].text;
        assert!(
            !out.contains("fixtureprefix") && !out.contains("fixturelead"),
            "{out}"
        );
        assert_eq!(out, &gate(text, &vault).unwrap());
    }

    #[test]
    fn a_section_that_cannot_be_made_safe_is_withheld_alone() {
        let input = [
            ("routes of R1", "S* 0.0.0.0/0 [1/0] via 192.0.2.1\n"),
            ("users of R1", "user a, note $9$ab\n"),
            (
                "interfaces of R1",
                "interface Gi0/1\n description fixture-community-3 printer\n",
            ),
        ];
        let sections = gate_sections(&input, &secrets());
        assert_eq!(
            sections
                .iter()
                .map(|s| s.label.as_str())
                .collect::<Vec<_>>(),
            ["routes of R1", "users of R1", "interfaces of R1"]
        );
        assert_eq!(
            sections.iter().map(|s| s.withheld).collect::<Vec<_>>(),
            [false, true, false]
        );
        assert_eq!(
            sections[1].text,
            "withheld: users of R1 held something that looks like a secret"
        );
        assert!(
            sections[0].text.contains("via 192.0.2.1"),
            "{}",
            sections[0].text
        );
        assert!(
            sections[2].text.contains("printer")
                && !sections[2].text.contains("fixture-community-3"),
            "{}",
            sections[2].text
        );
        // The whole result, encoded, passes the final gate as it stands.
        let json = json_of(&sections);
        assert!(!json.contains("$9$"), "{json}");
        assert_eq!(gate(&json, &secrets()).as_deref(), Ok(json.as_str()));
    }

    #[test]
    fn what_cannot_be_made_safe_is_withheld() {
        // A hash fragment too short for the shape rewrite still trips the
        // check, and the whole result is held back rather than half-cleaned.
        assert_eq!(gate("note $9$ab", &Secrets::default()), Err(Withheld));
        assert_eq!(gate("routes\n$9$x\n", &Secrets::default()), Err(Withheld));
        assert!(gate("plain text", &Secrets::default()).is_ok());
    }

    #[test]
    fn sections_are_made_safe_one_by_one() {
        let parts = [
            ("SW1", "interface Gi1/0/1\n description uplink\nsnmp-server community fixture-kw-0001 RO\n"),
            ("SW2", "banner motd ^ fixture-pass-0001 ^\nhostname SW2\n"),
            ("SW3", "note $9$ab\n"),
        ];
        let out = gate_sections(&parts, &secrets());
        assert_eq!(out.len(), 3);
        // A keyword secret the vault does not know, removed before encoding.
        assert!(
            !out[0].withheld
                && !out[0].text.contains("fixture-kw-0001")
                && out[0].text.contains("description uplink"),
            "{:?}",
            out[0]
        );
        // A vault value.
        assert!(
            !out[1].withheld
                && !out[1].text.contains("fixture-pass-0001")
                && out[1].text.contains("hostname SW2"),
            "{:?}",
            out[1]
        );
        // Only the part that still looks like a secret is withheld.
        assert!(
            out[2].withheld
                && out[2].text == "withheld: SW3 held something that looks like a secret",
            "{:?}",
            out[2]
        );
        // The parts assembled as JSON pass the final gate unchanged.
        let json =
            serde_json::to_string(&out.iter().map(|s| (&s.label, &s.text)).collect::<Vec<_>>())
                .unwrap();
        assert_eq!(gate(&json, &secrets()).as_deref(), Ok(json.as_str()));
    }

    // A diff marks each line it lists with `+` or `-` in front of it, at
    // the start of the line (IOS's top-level lines, Junos's `show |
    // compare`) or after the indent of the block it is in. The rules that
    // know a secret by the keyword starting its line did not look past
    // the mark, and neither did the check after them.
    #[test]
    fn a_secret_on_a_line_a_diff_marks_is_removed_and_the_mark_kept() {
        let preview = "Contextual Config Diffs:\n+snmp-server community FIXTURE-COMM-RO RO\n-crypto isakmp key FIXTURE-PSK-0007 address 192.0.2.7\n+snmp-server host 192.0.2.9 version 2c FIXTURE-TRAP-0008\ninterface GigabitEthernet1/0/1\n +description uplink\n-enable secret 5 $1$fixt$fixturefixturefixtur\n[edit protocols ospf area 0.0.0.0 interface ge-0/0/1]\n+    authentication-key FIXTURE-JUNOS-KEY;\n";
        let out = gate(preview, &Secrets::default()).unwrap();
        for gone in [
            "FIXTURE-COMM-RO",
            "FIXTURE-PSK-0007",
            "FIXTURE-TRAP-0008",
            "$1$fixt",
            "FIXTURE-JUNOS-KEY",
        ] {
            assert!(!out.contains(gone), "{gone} survived:\n{out}");
        }
        for kept in [
            "+snmp-server community ",
            "-crypto isakmp key ",
            " address 192.0.2.7",
            "+snmp-server host 192.0.2.9 version 2c ",
            " +description uplink",
            "-enable secret 5 ",
            "+    authentication-key ",
        ] {
            assert!(
                out.contains(kept),
                "{kept:?} is kept, its mark with it:\n{out}"
            );
        }
        // Lines that only begin with the sign are left as they are.
        let plain = "-----BEGIN CERTIFICATE-----\n--- a/file\n+++ b/file\n-1 hop\n";
        assert_eq!(gate(plain, &Secrets::default()).as_deref(), Ok(plain));
    }

    /// A firewall's policy translated for another vendor goes out as it was
    /// written: names, addresses, ports and keywords, nothing the gate takes.
    #[test]
    fn a_translated_policy_passes_the_gate_unchanged() {
        use corelens_policy::{emit, Map, PolicySet, Target};
        use corelens_topology::{DeviceIn, Row};
        let row = |command: &str, cols: &[(&str, &str)], extra: serde_json::Value| Row {
            command: command.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: extra.as_object().cloned().unwrap_or_default(),
            at: Some(1),
        };
        let asa = DeviceIn {
            device_id: "fw".into(),
            os: Some("cisco_asa".into()),
            tables: [
                ("fw_zone".to_string(), vec![row("show_nameif", &[("name", "inside"), ("interfaces", "GigabitEthernet1/2, inside")], serde_json::json!({"security": "100"})), row("show_nameif", &[("name", "outside"), ("interfaces", "GigabitEthernet1/1, outside")], serde_json::json!({"security": "0"}))]),
                ("fw_binding".to_string(), vec![row("show_running_config_access_group", &[("policy", "inside_in"), ("interface", "inside"), ("direction", "in")], serde_json::Value::Null)]),
                ("fw_object".to_string(), vec![row("show_running_config_object_network", &[("name", "USERS"), ("network", "192.0.2.0"), ("mask", "255.255.255.0")], serde_json::Value::Null)]),
                (
                    "fw_policy".to_string(),
                    vec![
                        row("show_running_config_access_list", &[("name", "inside_in"), ("seq", "1"), ("action", "permit"), ("src_addr", "USERS"), ("dst_addr", "any"), ("services", "tcp/443")], serde_json::json!({"text": "access-list inside_in extended permit tcp object USERS any eq https log"})),
                        row("show_running_config_access_list", &[("name", "inside_in"), ("seq", "2"), ("action", "deny"), ("src_addr", "any"), ("dst_addr", "198.51.100.0/24"), ("services", "ip")], serde_json::Value::Null),
                    ],
                ),
            ]
            .into(),
            ..Default::default()
        };
        let fgt = DeviceIn {
            device_id: "fgt".into(),
            os: Some("fortios".into()),
            tables: [
                (
                    "fw_object".to_string(),
                    vec![row(
                        "show_firewall_address",
                        &[("name", "LAN"), ("network", "10.0.0.0 255.255.255.0")],
                        serde_json::Value::Null,
                    )],
                ),
                (
                    "fw_policy".to_string(),
                    vec![row(
                        "show_firewall_policy",
                        &[
                            ("seq", "1"),
                            ("name", "LAN-OUT"),
                            ("src_zones", "lan"),
                            ("dst_zones", "wan1"),
                            ("src_addr", "LAN"),
                            ("dst_addr", "all"),
                            ("services", "ALL"),
                            ("action", "accept"),
                            ("nat", "enable"),
                        ],
                        serde_json::json!({"logtraffic": "all"}),
                    )],
                ),
            ]
            .into(),
            ..Default::default()
        };
        let texts = [
            emit(
                &PolicySet::read(&asa),
                Target::Fortios,
                &Map::new(&[("inside", "port2"), ("outside", "port1")]),
            )
            .text,
            emit(
                &PolicySet::read(&fgt),
                Target::Asa,
                &Map::new(&[("lan", "inside"), ("wan1", "outside")]),
            )
            .text,
        ];
        for text in &texts {
            assert!(
                text.contains("policy") || text.contains("access-list"),
                "{text}"
            );
            assert_eq!(gate(text, &secrets()).as_deref(), Ok(text.as_str()));
            assert_eq!(
                gate_sections(&[("translation", text)], &secrets())[0].text,
                *text
            );
        }
    }

    #[test]
    fn a_secret_in_a_json_field_is_removed_and_a_route_community_kept() {
        let none = Secrets::default();
        for (text, secret) in [
            (r#"{"snmp_community":"fake-comm-1"}"#, "fake-comm-1"),
            (r#"{"auth-password":"fake \"quoted\" pass"}"#, "quoted"),
        ] {
            if let Ok(clean) = gate(text, &none) {
                assert!(!clean.contains(secret), "{text}: {clean}");
            }
        }
        let held = Secrets::new(vec!["fake\"vault\\value".into()]);
        if let Ok(clean) = gate(r#"{"note":"fake\"vault\\value"}"#, &held) {
            assert!(!clean.contains("vault"), "{clean}");
        }
    }
}
