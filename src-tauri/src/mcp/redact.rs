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
//!    password, secret, community, key and PSK lines; and OpenWrt's
//!    (`super::openwrt::scrub`), whose uci syntax none of those reads.
//! 2. Every secret the unlocked vault holds, by value, wherever it occurs —
//!    in a banner, a description, a hostname somebody typed it into.
//! 3. Shapes no keyword announces: crypt hashes, providers' API keys.
//! 4. The check: the scrub's own `looks_clean`, and no vault secret left.

use std::sync::OnceLock;

use regex::Regex;

pub const MARK: &str = "<removed-by-corelens>";

/// The vault's secrets, for this call only. Zeroed when dropped, each copy
/// as well.
#[derive(Default, Clone)]
pub struct Secrets(Vec<zeroize::Zeroizing<String>>);

impl Secrets {
    pub fn new(mut values: Vec<String>) -> Secrets {
        values.retain(|v| !v.trim().is_empty());
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        values.dedup();
        Secrets(values.into_iter().map(zeroize::Zeroizing::new).collect())
    }

    /// The secrets themselves, to be joined with others into a new set.
    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|s| s.as_str())
    }
}

/// A result that could not be made safe, and so is not sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Withheld;

fn shapes() -> &'static [(Regex, &'static str)] {
    static S: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    S.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a fixed regex");
        vec![
            (
                r(r"\$(?:1|2[aby]?|5|6|7|8|9|14|y)\$[./A-Za-z0-9$=+-]{4,}"),
                MARK,
            ),
            (r(r"sk-ant-[A-Za-z0-9_-]{8,}"), MARK),
            // OpenAI's keys: `sk-`, `sk-proj-`, `sk-svcacct-`, `sk-admin-`.
            (
                r(r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}"),
                MARK,
            ),
        ]
    })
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

fn word_bounded(text: &str, secret: &str) -> String {
    // A secret too short to replace everywhere without wrecking the text is
    // replaced where it stands alone.
    let re = Regex::new(&format!(
        r"(^|[^A-Za-z0-9]){}($|[^A-Za-z0-9])",
        regex::escape(secret)
    ))
    .expect("an escaped literal");
    re.replace_all(text, |c: &regex::Captures| {
        format!("{}{MARK}{}", &c[1], &c[2])
    })
    .into_owned()
}

/// The text with the shapes of secrets removed (keys, hashes, API keys) —
/// what the app's log is held to on top of the secrets it remembers.
pub fn shapes_only(text: &str) -> String {
    let mut out = corelens_discover::fortigate_ipsec::mask_sa_keys(&key_blocks(text));
    for (re, rep) in shapes() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    out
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
    shapes_only(&out)
}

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
    let (plain, marks) = unmarked(text);
    let scrubbed = corelens_collect::scrub::scrub(&super::openwrt::scrub(&key_blocks(&plain)));
    // The vault's secrets are looked for with the marks back, so that one
    // beginning with the sign a mark is made of is found whole.
    let mut out = remarked(&scrubbed, &plain, &marks);
    for secret in &secrets.0 {
        let s = secret.as_str();
        out = if s.chars().count() >= 4 {
            out.replace(s, MARK)
        } else {
            word_bounded(&out, s)
        };
    }
    for (re, rep) in shapes() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    let survivor = secrets
        .0
        .iter()
        .any(|s| s.chars().count() >= 4 && out.contains(s.as_str()));
    if survivor || !corelens_collect::scrub::looks_clean(&unmarked(&out).0) {
        return Err(Withheld);
    }
    Ok(out)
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
        Some(parts) => parts.iter().map(|p| gate(p, secrets)).collect(),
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
mod tests {
    use super::*;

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
            "FGT (192.0.2.1) · FortiOS · `diagnose vpn tunnel list`\nOutput (31 line(s)):\n{list}"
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
}
