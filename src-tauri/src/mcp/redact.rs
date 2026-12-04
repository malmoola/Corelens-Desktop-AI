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

/// The vault's secrets, for this call only. Zeroed when dropped.
#[derive(Default)]
pub struct Secrets(Vec<zeroize::Zeroizing<String>>);

impl Secrets {
    pub fn new(mut values: Vec<String>) -> Secrets {
        values.retain(|v| !v.trim().is_empty());
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        values.dedup();
        Secrets(values.into_iter().map(zeroize::Zeroizing::new).collect())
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
            (r(r"\$(?:1|2[aby]?|5|6|7|8|9|14|y)\$[./A-Za-z0-9$=+-]{4,}"), MARK),
            (r(r"sk-ant-[A-Za-z0-9_-]{8,}"), MARK),
            // OpenAI's keys: `sk-`, `sk-proj-`, `sk-svcacct-`, `sk-admin-`.
            (r(r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}"), MARK),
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
    let re = Regex::new(&format!(r"(^|[^A-Za-z0-9]){}($|[^A-Za-z0-9])", regex::escape(secret))).expect("an escaped literal");
    re.replace_all(text, |c: &regex::Captures| format!("{}{MARK}{}", &c[1], &c[2])).into_owned()
}

/// The text with the shapes of secrets removed (keys, hashes, API keys) —
/// what the app's log is held to on top of the secrets it remembers.
pub fn shapes_only(text: &str) -> String {
    let mut out = key_blocks(text);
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

/// The text with every secret removed, or [`Withheld`].
pub fn gate(text: &str, secrets: &Secrets) -> Result<String, Withheld> {
    let mut out = corelens_collect::scrub::scrub(&super::openwrt::scrub(&key_blocks(text)));
    for secret in &secrets.0 {
        let s = secret.as_str();
        out = if s.chars().count() >= 4 { out.replace(s, MARK) } else { word_bounded(&out, s) };
    }
    for (re, rep) in shapes() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    let survivor = secrets.0.iter().any(|s| s.chars().count() >= 4 && out.contains(s.as_str()));
    if survivor || !corelens_collect::scrub::looks_clean(&out) {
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
#[cfg_attr(not(test), allow(dead_code))]
pub fn gate_sections(sections: &[(&str, &str)], secrets: &Secrets) -> Vec<Section> {
    sections
        .iter()
        .map(|&(label, text)| match gate(text, secrets) {
            Ok(text) => Section { label: label.to_string(), text, withheld: false },
            Err(Withheld) => Section {
                label: label.to_string(),
                text: format!("withheld: {label} held something that looks like a secret"),
                withheld: true,
            },
        })
        .collect()
}

/// What the client is told when a result was withheld.
pub const WITHHELD: &str = "This result was withheld: after removing passwords, keys and community strings it still looked \
as if it contained one, so it was not sent. The engineer can see it in Corelens. Ask for something narrower \
(a pipe filter, a line range, a different command).";

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> Secrets {
        Secrets::new(vec!["fixture-pass-0001".into(), "fixture-enable-0002".into(), "fixture-community-3".into(), "xyz".into()])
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
        assert!(!out.contains("fixture-pass-0001") && !out.contains("fixture-community-3"), "{out}");
        assert!(out.contains("hostxyz1"), "a short secret is not cut out of a longer word: {out}");
        assert!(out.contains(&format!(" {MARK}\n")), "a short secret standing alone is: {out}");
    }

    #[test]
    fn shapes_without_a_keyword_are_removed() {
        let text = "crypto key\n-----BEGIN RSA PRIVATE KEY-----\nMIIEfixturefixturefixture\n-----END RSA PRIVATE KEY-----\nnote $6$saltsalt$hashhashhash and sk-ant-api03-FIXTUREFIXTURE end\n";
        let out = gate(text, &Secrets::default()).unwrap();
        assert!(!out.contains("MIIE") && !out.contains("$6$") && !out.contains("sk-ant-api03"), "{out}");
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
        for gone in ["fixture-ppp-0001", "0822455D0A16FIXTURE", "fixture-isis-0004", "fixture-wifi-0002", "fixture-coa-0005", "fixture-psk-0006", "0822455D0A16FIXTFTP"] {
            assert!(!out.contains(gone), "{gone} survived:\n{out}");
        }
        // What is not a secret stays: the keyword and its type, and what
        // follows the value.
        assert!(out.contains("ppp chap password 0") && out.contains("level-2") && out.contains("address 192.0.2.99"), "{out}");
    }

    // What a show command prints of a key or a community has no keyword a
    // configuration rule knows.
    #[test]
    fn keys_and_communities_a_show_command_prints_are_removed() {
        let out = gate("Key-chain OSPF:\n    key 1 -- text \"fixture-chain-0003\"\n        accept lifetime (always valid) - (always valid) [valid now]\n", &Secrets::default()).unwrap();
        assert!(!out.contains("fixture-chain-0003") && out.contains("accept lifetime"), "{out}");
        let out = gate("Community name: fixture-comm-0007\nCommunity Index: fixture-comm-0007\nCommunity SecurityName: fixture-comm-0007\nstorage-type: nonvolatile\n", &Secrets::default()).unwrap();
        assert!(!out.contains("fixture-comm-0007") && out.contains("storage-type"), "{out}");
    }

    // The check read `level` as the secret of `enable secret level 5 5 …`
    // after the scrub had removed the hash, and the whole configuration was
    // withheld for it, every time.
    #[test]
    fn an_enable_secret_for_a_level_does_not_withhold_the_configuration() {
        let out = gate("hostname SW1\nenable secret level 5 5 $1$fixt$fixturefixturefixturefi\ninterface Vlan10\n", &Secrets::default());
        let out = out.expect("not withheld");
        assert!(!out.contains("$1$fixt") && out.contains("interface Vlan10"), "{out}");
    }

    // FortiOS writes a key with its first line after `set private-key "`.
    // The line rule took that line, the block rule then found no beginning,
    // and the body and the last line went out as they stood.
    #[test]
    fn a_private_key_that_begins_in_the_middle_of_a_line_is_removed_whole() {
        let text = "config vpn certificate local\n    edit \"fixture\"\n        set password ENC fixtureblob==\n        set private-key \"-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIFfixturefixturefixturefixture\nfixturefixturefixturefixture==\n-----END ENCRYPTED PRIVATE KEY-----\"\n    next\nend\n";
        let out = gate(text, &Secrets::default()).unwrap();
        assert!(!out.contains("MIIFfixture") && !out.contains("fixturefixture") && !out.contains("END ENCRYPTED PRIVATE KEY"), "{out}");
        assert!(out.contains("edit \"fixture\"") && out.contains("next"), "{out}");
    }

    // And the end of one whose beginning is not in what was asked for: a
    // page of a configuration that starts inside the block.
    #[test]
    fn the_end_of_a_private_key_without_its_beginning_is_removed() {
        let text = "MIIFfixturefixturefixturefixture\nfixturefixturefixturefixture==\n-----END RSA PRIVATE KEY-----\nhostname SW1\n";
        let out = gate(text, &Secrets::default()).unwrap();
        assert!(!out.contains("MIIFfixture") && !out.contains("fixturefixture=="), "{out}");
        assert!(out.contains("hostname SW1"), "{out}");
    }

    // A configuration quoted from by line keeps its lines where they were.
    #[test]
    fn a_configuration_made_safe_to_quote_keeps_its_line_numbers() {
        let text = "hostname FW1\n set private-key \"-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIFfixturefixturefixturefixture\n-----END ENCRYPTED PRIVATE KEY-----\"\nsnmp-server community fixture-ro-0001 RO\nend\n";
        let out = as_config(text);
        assert_eq!(out.lines().count(), text.lines().count(), "{out}");
        assert_eq!(out.lines().nth(4), Some(&*format!("snmp-server community {MARK} RO")));
        assert!(!out.contains("MIIFfixture") && !out.contains("fixture-ro-0001"), "{out}");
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
        let encoded_first = serde_json::to_string(&serde_json::json!({ "config": config })).unwrap();
        let gated = gate(&encoded_first, &Secrets::default()).expect("the check does not see it either");
        assert!(gated.contains("fixture-ro-0009"), "the case this guards against no longer happens: {gated}");

        let sections = gate_sections(&[("running-config of SW1", config)], &Secrets::default());
        assert_eq!(sections.len(), 1);
        assert!(!sections[0].withheld);
        let json = json_of(&sections);
        assert!(!json.contains("fixture-ro-0009"), "{json}");
        assert!(json.contains("hostname SW1") && json.contains("interface Vlan10") && json.contains(MARK), "{json}");
        assert_eq!(gate(&json, &Secrets::default()).as_deref(), Ok(json.as_str()));
    }

    #[test]
    fn a_vault_value_in_a_section_is_removed() {
        let sections = gate_sections(&[("interfaces", "interface Gi1/0/2\n description fixture-pass-0001 uplink\n")], &secrets());
        assert!(!sections[0].withheld);
        assert!(!sections[0].text.contains("fixture-pass-0001") && sections[0].text.contains("uplink"), "{}", sections[0].text);
        let json = json_of(&sections);
        assert_eq!(gate(&json, &secrets()).as_deref(), Ok(json.as_str()));
    }

    // A vault value with a hash's or an API key's shape inside it is
    // removed whole: were the shape removed first, the value would no
    // longer be found and what came before the shape would go out.
    #[test]
    fn a_vault_value_holding_a_secret_shape_is_removed_whole_in_a_section() {
        let vault = Secrets::new(vec!["fixtureprefix$1$fixture0001".into(), "fixturelead-sk-proj-FIXTUREFIXTUREFIXTURE0002".into()]);
        let text = "interface Gi1/0/2\n description fixtureprefix$1$fixture0001\n description fixturelead-sk-proj-FIXTUREFIXTUREFIXTURE0002\n";
        let sections = gate_sections(&[("interfaces", text)], &vault);
        assert!(!sections[0].withheld);
        let out = &sections[0].text;
        assert!(!out.contains("fixtureprefix") && !out.contains("fixturelead"), "{out}");
        assert_eq!(out, &gate(text, &vault).unwrap());
    }

    #[test]
    fn a_section_that_cannot_be_made_safe_is_withheld_alone() {
        let input = [
            ("routes of R1", "S* 0.0.0.0/0 [1/0] via 192.0.2.1\n"),
            ("users of R1", "user a, note $9$ab\n"),
            ("interfaces of R1", "interface Gi0/1\n description fixture-community-3 printer\n"),
        ];
        let sections = gate_sections(&input, &secrets());
        assert_eq!(sections.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["routes of R1", "users of R1", "interfaces of R1"]);
        assert_eq!(sections.iter().map(|s| s.withheld).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!(sections[1].text, "withheld: users of R1 held something that looks like a secret");
        assert!(sections[0].text.contains("via 192.0.2.1"), "{}", sections[0].text);
        assert!(sections[2].text.contains("printer") && !sections[2].text.contains("fixture-community-3"), "{}", sections[2].text);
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
}
