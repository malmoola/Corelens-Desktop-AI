//! Secrets out of a configuration before it is kept anywhere (the spec's
//! non-negotiable). Every kind the spec lists and the ones each
//! vendor adds: enable and username secrets, SNMP communities, pre-shared
//! keys, key-strings, `set password` / `set psksecret` (FortiOS), tunnel-group
//! keys (ASA), and the hashed forms Junos, EOS, NX-OS, PAN-OS and ArubaOS
//! write. The replacement says what was there, so a diff still shows a
//! secret changed without showing either value.
//!
//! Each rule knows a secret by the words before it and names the value
//! alone (the group `v`); everything else on the line stays as written.
//! [`scrub`] puts the same mark everywhere; [`scrub_with`] asks the caller
//! what to put in place of each value, so that a caller can write a mark
//! that is the same for the same value and different for another.

use std::ops::Range;
use std::sync::OnceLock;

use regex::{Regex, RegexSet};

/// A trap host's keywords, whole or shortened as far as IOS still tells
/// them apart (`ve`, not `v`, which is also `vrf`).
const INFORMS: &str = "in(?:f(?:o(?:r(?:ms?)?)?)?)?";
const TRAPS: &str = "tr(?:a(?:ps?)?)?";
/// A trap host and the word after it, which is its v1 community whatever
/// follows, unless it is a keyword ([`trap_host_keyword`]).
const TRAP_HOST: &str = r"^(\s*snmp-server host \S+(?: (?:informs?|traps?|vrf \S+|use-vrf \S+|udp-port \d+|port \d+))*) (?P<v>\S+)(.*)$";
const VERSION: &str = "ve(?:r(?:s(?:i(?:on?)?)?)?)?";

/// One rule: the line it reads, where the value is (the group `v`), and
/// how the mark is written.
struct Rule {
    re: Regex,
    /// Inside an XML element: the mark is written escaped, so the reply is
    /// still XML that reads back as the mark.
    xml: bool,
    /// A short number is not taken: a key chain's `key 1` numbers a key.
    short_number_ok: bool,
    /// Only a value in clear is taken: one that begins with a stored
    /// form's type (`5 …`, `sha512 …`) is left to the rules after.
    clear_only: bool,
    /// A word that stands where the value may: a keyword, or an address.
    /// Only a trap host's line has these.
    trap_host: bool,
}

/// Whether `value` begins with the type of a stored form and goes on
/// after it: `5 $1$…`, `sha512 $6$…`.
fn typed_form(value: &str) -> bool {
    let mut words = value.split_whitespace();
    let (Some(first), Some(_)) = (words.next(), words.next()) else {
        return false;
    };
    first.bytes().all(|b| b.is_ascii_digit())
        || matches!(
            first.to_ascii_lowercase().as_str(),
            "sha512" | "sha256" | "md5" | "encrypted" | "scrypt"
        )
}

/// The rules, applied in order to each line, and a set of them all to
/// tell which can match a line at all.
fn rules() -> &'static (Vec<Rule>, RegexSet) {
    static RULES: OnceLock<(Vec<Rule>, RegexSet)> = OnceLock::new();
    RULES.get_or_init(|| {
        // A value of one word may be written in quotes, and then hold spaces.
        let plain = |p: &str| Rule {
            re: Regex::new(&p.replace(r"(?P<v>\S+)", r#"(?P<v>"[^"]*"|\S+)"#))
                .expect("a fixed regex"),
            xml: false,
            short_number_ok: false,
            clear_only: false,
            trap_host: false,
        };
        let mut rules = vec![
            // What a show command prints of a key chain and of a community,
            // which no configuration keyword announces. Before the rule
            // below, which would read `--` as the value.
            plain(r"^(\s*key \d+ -- text) (?P<v>.*)$"),
            plain(r"(?i)^(\s*Community (?:name|Index|SecurityName):) *(?P<v>\S.*)$"),
            // An enable or a user's password in clear, which may hold
            // spaces: IOS takes the rest of the line as the password. Before
            // the rule below, which takes one word after a type digit. A
            // user's password in a stored form (`secret 5 …`, `secret
            // sha512 …`) is left to the rules after it, which keep what
            // follows the one word (NX-OS's `role network-admin`).
            plain(r"^(\s*enable (?:secret|password)(?: level \d+)?(?: (?:\d|sha512|md5))?) (?P<v>.*)$"),
            Rule {
                clear_only: true,
                ..plain(r"^(\s*username \S+.*? (?:secret|password)(?: 0)?) (?P<v>.*)$")
            },
            // A password, secret or key wherever its keyword stands in the
            // line, when a type digit and a value follow it: `ppp chap
            // password 0 …`, `ppp pap sent-username U password 7 …`,
            // `ip ftp password 7 …`, `security wpa psk set-key ascii 0 …`,
            // `server-key 0 …`, `crypto isakmp key 0 … address A`. The
            // keyword and its digit are kept. The keyword is a word of its
            // own (`message-digest-key 1 md5` is not `key 1 md5`), and a
            // key's number in its chain (`key 1`) has nothing after it.
            //
            // A line's or a PPP login's own password first: IOS takes the
            // rest of the line for it, spaces and all.
            plain(r"^(\s*(?:password \d|ppp chap password(?: \d)?)) (?P<v>.*)$"),
            plain(r"^(.*?(?:^|\s)(?:password|secret|key|server-key|set-key(?: ascii| hex)?) \d) (?P<v>\S+)(.*)$"),
            plain(r"^(\s*isis password) (?P<v>\S+)(.*)$"),
            // IS-IS: the area's and the domain's passwords, and IOS XR's
            // per-level and per-interface ones (a keychain is a name).
            plain(r"^(\s*(?:area|domain)-password(?: (?:hmac-md5|text))?(?: (?:encrypted|clear))?) (?P<v>\S+)"),
            plain(r"^(\s*(?:lsp|hello)-password(?: (?:hmac-md5|text))?(?: (?:encrypted|clear))?) (?P<v>\S+)"),
            // A value an IOS XR or NX-OS line marks as stored or in clear.
            plain(r"(?:^|\s)((?:password|secret|key|key-string)(?: \d)? (?:encrypted|clear)) (?P<v>\S+)"),
            // AOS-CX writes `ciphertext` or `plaintext` before a value.
            plain(r"(?:^|\s)((?:password|key|secret|community|auth-pass|priv-pass|psk|passphrase|pre-shared-key)(?: \d)? (?:ciphertext|plaintext)) (?P<v>\S+)"),
            // Cisco IOS / IOS-XE / NX-OS / XR
            plain(r"^(\s*username \S+.*? (?:secret|password)(?: (?:\d{1,2}|sha512|sha256|md5))?) (?P<v>\S+)(.*)$"),
            plain(r"^(\s*snmp-server community(?: (?:0|7|clear|encrypted))?) (?P<v>\S+)(.*)$"),
            plain(r"^(\s*snmp-server (?:host|user) .*?(?:auth|priv|md5|sha)) (?P<v>.*)$"),
            plain(r"^(\s*(?:tacacs-server|radius-server) key(?: \d)?) (?P<v>.*)$"),
            // The community after a v1/v2c trap host, and the key on a
            // server line — forms the rules above did not reach. A trap
            // host's keywords may be shortened (`inf vers 2c`), as IOS
            // takes them.
            plain(&format!(r"^(\s*snmp-server host \S+(?: (?:{INFORMS}|{TRAPS}|vrf \S+|udp-port \d+))* {VERSION} (?:1|2c)) (?P<v>\S+)(.*)$")),
            Rule {
                trap_host: true,
                ..plain(TRAP_HOST)
            },
            // ASA names the interface before the host, and the community
            // after its own keyword.
            plain(r"^(\s*snmp-server host .*?\scommunity(?: \d)?) (?P<v>\S+)"),
            plain(r"^(\s*(?:radius-server|tacacs-server) host .*? key(?: \d)?(?: (?:ciphertext|plaintext))?) (?P<v>\S+)(.*)$"),
            plain(r"^(\s*server-private .*? key(?: \d)?) (?P<v>\S+)(.*)$"),
            Rule {
                short_number_ok: true,
                ..plain(r"^(\s*key(?: \d)?) (?:7 )?(?P<v>\S+)$")
            },
            plain(r"^(\s*pac key(?: \d)?) (?P<v>\S+)"),
            plain(r"^(\s*key-string(?: \d)?) (?P<v>.*)$"),
            plain(r"^(\s*key config-key password-encrypt) (?P<v>\S+)"),
            plain(r"^(\s*crypto isakmp key) (?P<v>\S+)( .*)$"),
            plain(r"^(\s*pre-shared-key(?: local| remote)?(?: \d)?) (?P<v>.*)$"),
            plain(r"(?:^|\s)(pre-share key(?: \d)?) (?P<v>\S+)"),
            plain(r"^(\s*(?:ip )?ospf (?:authentication-key|message-digest-key \d+ \S+)(?: \d)?) (?P<v>.*)$"),
            plain(r"^(\s*area \S+ (?:virtual-link|sham-link) .*?(?:authentication-key|message-digest-key \d+ \S+)(?: \d)?) (?P<v>\S+)(.*)$"),
            plain(r"^(\s*(?:ip |ipv6 )?nhrp authentication(?: \d)?) (?P<v>\S+)"),
            // What `show standby`, `show vrrp` and `show glbp` print of a
            // group's key, and `show vtp password`.
            plain(r"^(\s*(?i:authentication) text(?:, string)?) (?P<v>\S.*)$"),
            plain(r"^(\s*(?i:vtp password)\s*:) *(?P<v>\S.*)$"),
            // A v1 or v2c community as `show snmp group` and `show snmp
            // host` name it.
            plain(r"^(\s*(?i:groupname):) *(?P<v>\S+)(\s+(?i:security model): ?v(?:1|2c).*)$"),
            plain(r"(?:^|\s)((?i:user):) *(?P<v>\S+)(\s+(?i:security model): ?v(?:1|2c).*)$"),
            // OSPFv3's IPsec keys, and EIGRP's named mode.
            plain(r"(?:^|\s)((?:authentication|encryption) ipsec spi \d+) (?P<v>.*)$"),
            plain(r"(?:^|\s)(authentication mode hmac-sha-256(?: \d)?) (?P<v>\S+)"),
            plain(r"^(\s*neighbor \S+ password(?: \d)?) (?P<v>.*)$"),
            // A group's key, or its text password alone after
            // `authentication`; `authentication md5 key-chain NAME` names
            // a chain and stays.
            plain(r"^(\s*(?:standby|vrrp|glbp) \d+ authentication (?:md5 key-string|text)(?: \d)?) (?P<v>.*)$"),
            plain(r"^(\s*(?:standby|vrrp|glbp) \d+ authentication(?: \d)?) (?P<v>\S+)$"),
            plain(r"^(\s*(?:ntp|tunnel) (?:authentication-key \d+ \S+|key)(?: \d)?) (?P<v>.*)$"),
            // A group's key on a line of its own under the group, as NX-OS
            // writes it (no `standby N` or `vrrp N` in front), a MACsec
            // key, and an interface's key as IOS XR writes it. Each asks
            // for a value: `authentication md5 key-chain NAME` names a
            // chain and `authentication text` alone sets a mode.
            plain(r"^(\s*authentication md5 key-string(?: \d)?) (?P<v>\S.*)$"),
            plain(r"^(\s*authentication text) (?P<v>\S.*)$"),
            plain(r"^(\s*key-octet-string(?: \d)?) (?P<v>\S.*)$"),
            plain(r"^(\s*message-digest-key \d+ \S+(?: encrypted| clear)?(?: \d)?) (?P<v>\S.*)$"),
            plain(r"^(\s*authentication-key(?: encrypted| clear)?(?: \d)?) (?P<v>\S.*)$"),
            plain(r"^(\s*(?:password|secret)(?: \d{1,2})?) (?P<v>\S+)$"),
            plain(r"^(\s*wpa-psk(?: ascii| hex)?(?: \d)?) (?P<v>.*)$"),
            // AireOS writes the key before the WLAN's number.
            plain(r"(?:^|\s)(psk set-key (?:ascii|hex)) (?P<v>\S+)"),
            // ArubaOS controllers.
            plain(r"^(\s*(?:wpa-passphrase|psk-passphrase)) (?P<v>\S+)"),
            // ASA
            plain(r"^(\s*(?:ikev1 |ikev2 )?(?:pre-shared-key|local-authentication pre-shared-key|remote-authentication pre-shared-key)) (?P<v>.*)$"),
            plain(r"^(\s*passwd(?: \S+)?) (?P<v>\S+) encrypted$"),
            plain(r"^(\s*(?:aaa-server \S+ \(\S+\) host \S+|ldap-login-password|failover key)) (?P<v>.*)$"),
            // FortiOS
            plain(r#"^(\s*set (?:password|passwd|psksecret|secret|key|auth-password-l1|auth-password-l2|priv-password|community|private-key|passphrase|auth-password|presharedkey|psk|wpa|ppk-secret|secondary-secret|tertiary-secret|ipsec-key|radius-secret|ha-mgmt-password|admin-password)) (?P<v>.*)$"#),
            // An SNMPv3 user's two passwords, a manual IPsec key's two
            // halves, an OSPF interface's key (with its number, where it
            // has one), a key chain's string, and an API user's key.
            plain(r#"^(\s*set (?:auth-pwd|priv-pwd|authkey|enckey|authentication-key|key-string|md5-key|api-key|apikey|token|access-token|client-secret|server-key|auth-key)) (?P<v>.*)$"#),
            plain(r#"^(\s*set \S*(?:password|secret|psk|community)\S*) (?P<v>.*)$"#),
            // Junos
            plain(r#"(?:^|\s)((?:set|delete|activate|deactivate|protect|unprotect|annotate|\[edit)(?: \S+)*? snmp community) (?P<v>"[^"]*"|[^\s\]]+)(.*)$"#),
            plain(r#"^(\s*(?:encrypted-password|plain-text-password-value|pre-shared-key (?:ascii-text|hexadecimal)|authentication-key|key \d+ secret|secret|md5 \d+ key)) (?P<v>.*)$"#),
            plain(r#"((?:secret|authentication-key|privacy-key|authentication-password|privacy-password|ascii-text|hexadecimal|encrypted-password|community-name|value)) (?P<v>"\$\d+\$[^"]*"(?: ## SECRET-DATA)?)"#),
            plain(r"(?:^|\s)(authentication-key \d+ type \S+ value) (?P<v>\S+)"),
            // The same values in Junos's and PAN-OS's XML (`| display
            // xml`, the XML API): the element's text goes, written so the
            // reply is still XML that reads back as the marker. A key with
            // elements inside it is not a value.
            Rule {
                xml: true,
                ..plain(r"(<(?:secret|simple-password|encrypted-password|plain-text-password-value|ascii-text|hexadecimal|authentication-key|privacy-key|authentication-password|privacy-password|key|pre-shared-key|shared-secret|phash|password|community|community-string|snmp-community-string|authpwd|privpwd|auth-password|priv-password|api-key|passphrase|psk|private-key|secret-key|token)(?:\s[^>]*)?>)(?P<v>[^<]+)(</[^>]+>)")
            },
            // PAN-OS (set format). A key's number in its chain is no value.
            Rule {
                short_number_ok: true,
                ..plain(r"^(.*\b(?:phash|password|pre-shared-key|key|secret|community|community-string|auth-password|priv-password|authpwd|privpwd|passphrase)) (?P<v>\S+)$")
            },
            // Arista EOS
            plain(r"^(\s*(?:enable|username \S+) (?:secret|password) (?:sha512|md5|0|7)) (?P<v>.*)$"),
            // ArubaOS-Switch / AOS-CX
            plain(r"^(\s*(?:password (?:manager|operator)(?: user-name \S+)?|user \S+ password|password) (?:sha1|sha256|plaintext|ciphertext)) (?P<v>.*)$"),
            plain(r"^(\s*(?:radius-server|tacacs-server) host \S+ key) (?P<v>.*)$"),
            plain(r"^(\s*snmp(?:v3)?-server (?:community|user) \S+.*?(?:auth|priv) \S+) (?P<v>.*)$"),
            plain(r"^(\s*snmpv3 user \S+ .*?\bauth (?:sha|md5)\S*) (?P<v>.*)$"),
            // Huawei / Comware
            plain(r"^(.*\b(?:password|authentication-mode|pre-shared-key|key|community) (?:cipher|simple|irreversible-cipher|hash)) (?P<v>.*)$"),
            plain(r"^(\s*snmp-agent community (?:read|write)(?: (?:cipher|simple))?) (?P<v>\S+)(.*)$"),
            plain(r"(?:^|\s)((?:authentication-mode|privacy-mode)(?: [a-z0-9-]+)?(?: \d+)? (?:cipher|simple|plain)) (?P<v>\S+)"),
            plain(r"(?:^|\s)((?:shared-key|pass-phrase|key (?:authentication|accounting))(?: (?:cipher|simple))?) (?P<v>\S+)"),
            // MikroTik RouterOS: `name=value` on a command line.
            plain(r#"(?i)(?:^|\s)([\w.-]*(?:password|secret|passphrase|pre-?shared-key|private-key|psk)=)(?P<v>"[^"]*"|\S+)"#),
            // A UniFi switch's `mca-dump`: the guest portal's token.
            plain(r#"("guest_token": ")(?P<v>[^"]*)(")"#),
        ];
        for rule in &mut rules {
            // Every rule reads one line.
            rule.re = Regex::new(&format!("(?m){}", rule.re.as_str())).expect("a fixed regex");
        }
        let set = RegexSet::new(rules.iter().map(|r| r.re.as_str())).expect("fixed regexes");
        (rules, set)
    })
}

/// What stands where a secret was.
pub const REMOVED: &str = "<removed-by-corelens>";

/// The mark written inside XML.
const REMOVED_XML: &str = "&lt;removed-by-corelens&gt;";

/// Whether the word after a trap host is one of its keywords, or an
/// address (ASA names the interface before the host), and no community.
fn trap_host_keyword(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    word.parse::<std::net::IpAddr>().is_ok()
        || [
            ("informs", 2),
            ("traps", 2),
            ("version", 2),
            ("vrf", 3),
            ("use-vrf", 3),
            ("udp-port", 3),
            ("port", 4),
            ("community", 4),
            ("source-interface", 6),
            ("filter-vrf", 6),
        ]
        .iter()
        .any(|(k, least)| w.len() >= *least && k.starts_with(w.as_str()))
}

/// Where a configuration line may begin inside `line`, beside its start:
/// after a device's prompt (a terminal's log), and after what a device's
/// own log writes before the command it recorded (`|snmp-server …`,
/// `logged command:…`, `cmd=…`, `command '…`). The rules know a secret by
/// the keyword its line begins with, so each is read from there as well.
fn commands_within(line: &str) -> Vec<usize> {
    static RE: OnceLock<[Regex; 2]> = OnceLock::new();
    if !line.contains(['#', '>', ']', '$', '|', ':', '=', '\'']) {
        return Vec::new();
    }
    let [prompt, logged] = RE.get_or_init(|| {
        [
            Regex::new(r"^\s*(?:\[[^\]\s]+\]|<[^>\s]+>|[^\s#>$|]+(?: \([^)]*\))? ?[#>$])\s*")
                .expect("a fixed regex"),
            Regex::new(r#"\||(?i:\b(?:logged command|cmd|command)\s*[:=]?\s*['"]?)"#)
                .expect("a fixed regex"),
        ]
    });
    prompt
        .find(line)
        .into_iter()
        .chain(logged.find_iter(line))
        .map(|m| m.end())
        .filter(|at| *at > 0 && *at < line.len())
        .collect()
}

/// A line no rule reads: what a person wrote about a thing, which says
/// `password` or `key` in a sentence and holds none.
fn is_prose(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*(?:set )?(?:description|alias|comments?|remark)\b").expect("a fixed regex")
    })
    .is_match(line)
}

/// Whether a value is one a mark has already taken, or nothing a secret
/// could be (`{`, `;`).
fn not_a_value(v: &str) -> bool {
    v.trim_start_matches('"')
        .starts_with("<removed-by-corelens")
        || v.starts_with(REMOVED_XML)
        || !v.bytes().any(|b| b.is_ascii_alphanumeric())
}

/// The mark a caller writes for a value: given the line up to the value
/// (`… password 7 `) and the value itself.
pub type Marker<'a> = &'a dyn Fn(&str, &str) -> String;

/// `line` (one line, without its end) through every rule.
fn scrub_line(line: &str, mark: Marker) -> String {
    let (rules, set) = rules();
    let hits = set.matches(line);
    if !hits.matched_any() {
        return line.to_string();
    }
    let mut out = line.to_string();
    for at in hits.iter() {
        out = apply(&rules[at], &out, mark);
    }
    out
}

/// `line` through one rule.
fn apply(rule: &Rule, line: &str, mark: Marker) -> String {
    rule.re
        .replace_all(line, |c: &regex::Captures| {
            let whole = c.get(0).expect("the match");
            let Some(v) = c.name("v") else {
                return whole.as_str().to_string();
            };
            let value = v.as_str();
            if value.is_empty()
                || not_a_value(value)
                || (rule.short_number_ok
                    && value.len() <= 4
                    && value.bytes().all(|b| b.is_ascii_digit()))
                || (rule.clear_only && typed_form(value))
                || (rule.trap_host && trap_host_keyword(value))
            {
                return whole.as_str().to_string();
            }
            let m = mark(&line[..v.start()], value);
            let m = if rule.xml {
                m.replace('<', "&lt;").replace('>', "&gt;")
            } else {
                m
            };
            format!(
                "{}{m}{}",
                &line[whole.start()..v.start()],
                &line[v.end()..whole.end()]
            )
        })
        .into_owned()
}

/// What is still read of a prose line: a password's, a secret's or a
/// key's stored form after its type digit (`description password 7 …`),
/// which is a secret wherever it stands. A digit that is no type (`key 1
/// of 3`) is not taken.
fn scrub_prose(line: &str, mark: Marker) -> String {
    static RULE: OnceLock<Rule> = OnceLock::new();
    let rule = RULE.get_or_init(|| Rule {
        re: Regex::new(r"(?i)^(.*?(?:^|\s)(?:password|secret|key) [05-9]) (?P<v>\S+)(.*)$")
            .expect("a fixed regex"),
        xml: false,
        short_number_ok: false,
        clear_only: false,
        trap_host: false,
    });
    apply(rule, line, mark)
}

/// Where `a` and `b` differ: the part of `a` between what they begin with
/// and what they end with.
pub fn taken_out(a: &str, b: &str) -> Range<usize> {
    let head = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .bytes()
        .rev()
        .zip(b[head.min(b.len())..].bytes().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let end = a.len() - tail;
    if a.is_char_boundary(head) && a.is_char_boundary(end) && head <= end {
        head..end
    } else {
        0..a.len()
    }
}

/// `line` through the rules as a device reads it whatever its case: the
/// rules are written in lower case, and `SNMP-SERVER COMMUNITY X` sets a
/// community all the same. The value is taken from the line as written.
/// Only a line whose first word is in capitals past its first letter is
/// read so: a heading in title case (`Key  Value`) is not a command.
fn scrub_line_any_case(line: &str, mark: Marker) -> String {
    let out = scrub_line(line, mark);
    // Typed in capitals, not a show command's title case (`Key Value`).
    let first = line.split_whitespace().next().unwrap_or("");
    let shouted = first.chars().skip(1).any(|c| c.is_ascii_uppercase());
    if out != line || !line.is_ascii() || !shouted {
        return out;
    }
    let lower = line.to_ascii_lowercase();
    let read = scrub_line(&lower, &|_, _| REMOVED.to_string());
    if read == lower {
        return out;
    }
    let at = taken_out(&lower, &read);
    format!(
        "{}{}{}",
        &line[..at.start],
        mark(&line[..at.start], &line[at.clone()]),
        &line[at.end..]
    )
}

/// One line, as prose or as configuration.
fn scrub_either(line: &str, mark: Marker) -> String {
    if is_prose(line) {
        scrub_prose(line, mark)
    } else {
        scrub_line_any_case(line, mark)
    }
}

/// A configuration with its secrets removed, each replaced by the same
/// mark.
pub fn scrub(text: &str) -> String {
    scrub_with(text, &|_, _| REMOVED.to_string())
}

/// The words of `line` that only say it is taken out again (`no `, `undo `):
/// what follows is the line itself, its secret included.
fn negation(line: &str) -> usize {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    ["no ", "undo ", "default "]
        .into_iter()
        .find(|n| {
            rest.get(..n.len())
                .is_some_and(|w| w.eq_ignore_ascii_case(n))
        })
        .map_or(0, |n| indent + n.len())
}

/// [`scrub_either`], of the line a `no` takes out as of the line itself.
fn scrub_negated(line: &str, mark: Marker) -> String {
    let whole = scrub_either(line, mark);
    match negation(&whole) {
        0 => whole,
        at => format!("{}{}", &whole[..at], scrub_either(&whole[at..], mark)),
    }
}

/// A configuration with its secrets removed, each replaced by what `mark`
/// writes for it.
pub fn scrub_with(text: &str, mark: Marker) -> String {
    // Values known by the block they stand in, first: a line rule may
    // change the line that opens the block.
    let mut out = text.to_string();
    let mut blocks = fortios_community_values(&out);
    blocks.extend(junos_community_values(&out));
    blocks.extend(routeros_community_values(&out));
    blocks.extend(community_table_values(&out));
    blocks.sort_by_key(|r| r.start);
    // Two readers may name one value, or parts of it: it is taken out once.
    blocks.dedup_by(|next, kept| {
        let meet = next.start < kept.end;
        if meet {
            kept.end = kept.end.max(next.end);
        }
        meet
    });
    // From the last to the first, so the places still to do stay put.
    for value in blocks.into_iter().rev() {
        let m = mark(&out[..value.start], &out[value.clone()]);
        out.replace_range(value, &m);
    }
    let mut lines = String::with_capacity(out.len());
    for line in out.split_inclusive('\n') {
        let (body, end) = match line.strip_suffix('\n') {
            Some(b) => (b, "\n"),
            None => (line, ""),
        };
        let mut body = scrub_negated(body, mark);
        // From the last to the first, so the places still to do stay put.
        for at in commands_within(&body).into_iter().rev() {
            let Some(tail) = body.get(at..) else { continue };
            let tail = scrub_negated(tail, mark);
            body.truncate(at);
            body.push_str(&tail);
        }
        lines.push_str(&body);
        lines.push_str(end);
    }
    // The keys a FortiGate's IPsec SAs encrypt with now, which its tunnel
    // list prints after `key=`.
    corelens_discover::fortigate_ipsec::mask_sa_keys(&lines)
}

/// Where FortiOS has written a v1/v2c community, as byte ranges of the
/// values. It is the name of its entry: under `config system snmp
/// community`, what `set name` holds. No keyword on that line says so,
/// and `set name` anywhere else is an ordinary name, so the block is
/// followed: a `config` inside it (the hosts of an entry) goes one deeper
/// and its `end` comes back, and only a name directly under the block is
/// a community.
fn fortios_community_values(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    let mut at = 0usize;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let words = body.trim();
        if depth == 0 {
            if words == "config system snmp community" {
                depth = 1;
            }
        } else if words == "end" {
            depth -= 1;
        } else if words.starts_with("config ") {
            depth += 1;
        } else if depth == 1 {
            let Some(after) = words.strip_prefix("set name") else {
                continue;
            };
            let value = after.trim_start();
            if value.is_empty() || value.len() == after.len() {
                continue;
            }
            let indent = body.len() - body.trim_start().len();
            let from = start + indent + (words.len() - value.len());
            found.push(from..start + indent + words.len());
        }
    }
    found
}

/// Where Junos has written a community in its hierarchical form: the name
/// of a `community` directly under `snmp { }`. A `community` under
/// `policy-options` is a name of routes, and stays.
///
/// `show configuration snmp` prints the communities with no `snmp {`
/// around them. One at the top of the text is still an SNMP community
/// unless its block sets `members`, as a community of routes does.
///
/// `| display inheritance` names an inherited community in a comment of its
/// own above it (`## 'X' was inherited from group 'G'`), which goes with
/// it.
fn junos_community_values(text: &str) -> Vec<Range<usize>> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r#"^\s*(?:(?:inactive|protect|active): )*community (?P<v>"[^"]*"|[^\s;{]+)\s*[;{]"#,
        )
        .expect("a fixed regex")
    });
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    // Whether the block opened on line `n` sets nothing directly inside it
    // that only a community of routes does.
    let snmp_block = |n: usize| {
        let mut depth = 0usize;
        for line in &lines[n..] {
            let words = line.trim();
            if depth == 1
                && ["members", "invert-match"]
                    .iter()
                    .any(|k| words.split_whitespace().next() == Some(k))
            {
                return false;
            }
            if words.ends_with('{') {
                depth += 1;
            } else if words == "}" || words.starts_with("} ") {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return true;
                }
            }
        }
        true
    };
    static INHERITED: OnceLock<Regex> = OnceLock::new();
    let inherited = INHERITED.get_or_init(|| {
        Regex::new(r"^\s*## '(?P<v>[^']+)' was inherited from group").expect("a fixed regex")
    });
    let mut comments: Vec<Range<usize>> = Vec::new();
    let mut found = Vec::new();
    let mut path: Vec<String> = Vec::new();
    let mut at = 0usize;
    for (n, line) in lines.iter().enumerate() {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let words = body.trim();
        if words.starts_with("##") {
            if let Some(v) = inherited.captures(body).and_then(|c| c.name("v")) {
                if !not_a_value(v.as_str()) {
                    comments.push(start + v.start()..start + v.end());
                }
            }
            continue;
        }
        let above = std::mem::take(&mut comments);
        let under_snmp = match path.last().map(String::as_str) {
            Some("snmp") => true,
            None => words.ends_with('{') && re.is_match(body) && snmp_block(n),
            _ => false,
        };
        if under_snmp {
            if let Some(v) = re.captures(body).and_then(|c| c.name("v")) {
                found.extend(above);
                if !not_a_value(v.as_str()) {
                    found.push(start + v.start()..start + v.end());
                }
            }
        }
        if let Some(head) = words.strip_suffix('{') {
            path.push(
                head.split_whitespace()
                    .find(|w| !w.ends_with(':'))
                    .unwrap_or_default()
                    .to_string(),
            );
        } else if words == "}" || words.starts_with("} ") {
            path.pop();
        }
    }
    found
}

/// Where a table of communities holds them: the first word of each row
/// under a heading that begins with `Community` (`show snmp` on NX-OS,
/// `show snmp-server` on ArubaOS-Switch), to the next empty line or the
/// first that is not laid out as a row: one word, or a word with the second
/// column under its heading or after a gap. A word as long as the column is
/// wide leaves one space.
fn community_table_values(text: &str) -> Vec<Range<usize>> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let heading = RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*community(?: name| string)?\s{2,}.*\b(?:group|access|view|context|acl|type|status)\b").expect("a fixed regex")
    });
    let mut found = Vec::new();
    // Where the second column begins, while in a table.
    let mut second: Option<usize> = None;
    let mut at = 0usize;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_end();
        let indent = body.len() - body.trim_start().len();
        if heading.is_match(body) {
            // Past the last gap of two inside the first heading's words.
            let gap = body[indent..].find("  ").map_or(body.len(), |g| indent + g);
            let rest = &body[gap..];
            second = Some(gap + rest.len() - rest.trim_start().len());
            continue;
        }
        let Some(column) = second else { continue };
        let Some(word) = body.split_whitespace().next() else {
            second = None;
            continue;
        };
        let end = indent + word.len();
        let gap = body[end..].len() - body[end..].trim_start().len();
        let row =
            end == body.len() || gap >= 2 || body[end..].starts_with('\t') || end + gap >= column;
        if !row {
            second = None;
            continue;
        }
        if !not_a_value(word) {
            found.push(start + indent..start + end);
        }
    }
    found
}

/// Where RouterOS has written a community: `name=` on a line of the
/// `/snmp community` section of an export, or after it on the same line.
fn routeros_community_values(text: &str) -> Vec<Range<usize>> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r#"(?:^|\s)name=(?P<v>"[^"]*"|\S+)"#).expect("a fixed regex"));
    let mut found = Vec::new();
    let mut inside = false;
    let mut at = 0usize;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let words = body.trim_start();
        let (this_line, rest) = if let Some(after) = words.strip_prefix('/') {
            inside = after.starts_with("snmp community");
            (inside, after.strip_prefix("snmp community").unwrap_or(""))
        } else {
            (inside, words)
        };
        if !this_line {
            continue;
        }
        let offset = body.len() - rest.len();
        for c in re.captures_iter(rest) {
            if let Some(v) = c.name("v") {
                if !not_a_value(v.as_str()) {
                    found.push(start + offset + v.start()..start + offset + v.end());
                }
            }
        }
    }
    found
}

/// True when nothing that looks like a secret survived the scrub — the
/// check a test runs over every fixture, and the collector runs before a
/// configuration is written anywhere.
pub fn looks_clean(text: &str) -> bool {
    // The optional `5` / `7` / `9` before a Cisco value is the encryption type, not the secret.
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(&format!(r"(?mi)^\s*(?:enable secret(?: level \d+)?|snmp-server community|snmp-server host \S+(?: \S+)*? {VERSION} (?:1|2c)|(?:radius-server|tacacs-server) host .*? key(?: \d)?|server-private .*? key(?: \d)?|set password|set psksecret|pre-shared-key|key-string|tunnel-group .* key|encrypted-password)(?: (?:\d|sha512|sha256|md5))? (\S+)")).expect("a fixed regex"));
    static TRAP: OnceLock<Regex> = OnceLock::new();
    let trap = TRAP.get_or_init(|| Regex::new(TRAP_HOST).expect("a fixed regex"));
    let left = |line: &str| {
        re.captures(line)
            .is_some_and(|c| !c[1].starts_with("<removed-by-corelens"))
            || trap.captures(line).is_some_and(|c| {
                let v = &c["v"];
                !v.starts_with("<removed-by-corelens") && !trap_host_keyword(v)
            })
    };
    let survivor = text.lines().any(|l| {
        left(l)
            || left(&l[negation(l)..])
            || commands_within(l)
                .into_iter()
                .filter_map(|at| l.get(at..))
                .any(left)
    });
    let marked = |v: &str| v.trim_matches('"').starts_with("<removed-by-corelens");
    let community = fortios_community_values(text)
        .into_iter()
        .chain(junos_community_values(text))
        .chain(routeros_community_values(text))
        .chain(community_table_values(text))
        .any(|value| !marked(&text[value]));
    !survivor
        && !community
        && !corelens_discover::fortigate_ipsec::holds_sa_key(text)
        && !text.contains("$9$")
        && !text.contains("$1$")
        && !text.contains("$5$")
        && !text.contains("$8$")
        && !text.contains("$6$")
        && !text.contains("%^%#")
        && !text.contains("%$%$")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_of_communities_ends_where_its_rows_do() {
        let nxos = "Community            Group / Access      context    acl_filter\n---------            --------------      -------    ----------\nEXAMPLE-VALUE-A      network-operator\nEXAMPLE-VALUE-LONGER-THAN-ITS-COLUMN network-admin\nEXAMPLE-VALUE-ALONE\nsw1# show running-config\nsnmp-server location Hall 4\ninterface Ethernet1/1\n  description uplink\n";
        let out = scrub(nxos);
        assert!(!out.contains("EXAMPLE-VALUE"), "{out}");
        for kept in [
            "sw1# show running-config",
            "snmp-server location Hall 4",
            "interface Ethernet1/1",
            "  description uplink",
        ] {
            assert!(out.contains(kept), "{kept}: {out}");
        }
        let aruba = " Community Name       MIB View Write Access\n -------------------- -------- ------------\n EXAMPLE-VALUE        Operator Restricted\n\nhostname x\n";
        let out = scrub(aruba);
        assert!(!out.contains("EXAMPLE-VALUE"), "{out}");
        assert!(out.contains("hostname x"), "{out}");
    }

    /// One value two readers name is taken out once, whatever part of it
    /// each of them names.
    #[test]
    fn values_named_twice_do_not_trip_the_scrub() {
        for text in [
            "/snmp community\nCommunity      Access\nname=EXAMPLE-VALUE      ro\n",
            "/snmp community\nCommunity      Access\nadd name=\"EXAMPLE-VALUE é\"      ro\n",
        ] {
            let out = scrub(text);
            assert!(!out.contains("EXAMPLE-VALUE"), "{out}");
        }
    }

    #[test]
    fn a_routeros_secret_under_any_of_its_names_is_masked() {
        for l in [
            "add interface=wg1 preshared-key=\"EXAMPLE-VALUE\" public-key=abc",
            "add name=l2tp1 ipsec-secret=EXAMPLE-VALUE",
            "set wifi1 security.passphrase=EXAMPLE-VALUE",
        ] {
            assert!(!scrub(l).contains("EXAMPLE-VALUE"), "{l}");
        }
    }

    /// Every kind the spec names, and each vendor's spelling. The values are
    /// obviously fake — a test fixture is never a plausible credential.
    const CONFIG: &str = r#"
hostname EDGE-1
enable secret 5 $1$FAKE$notarealhashxxxxxxxxxxxxxx
enable password 7 0123456789ABCDEF
username admin privilege 15 secret 9 $9$FAKE.notreal
username readonly password 7 0102030405
snmp-server community FAKE-COMMUNITY RO
snmp-server community FAKE-RW RW ACL-MGMT
snmp-server user v3user grp v3 auth sha FAKEAUTH priv aes 128 FAKEPRIV
tacacs-server key 7 0123456789
radius-server key FAKE-RADIUS
crypto isakmp key FAKE-PSK address 192.0.2.99
key chain OSPF
 key 1
  key-string 7 FAKEKEYSTRING
interface Tunnel0
 tunnel key 12345
 ip ospf authentication-key 7 FAKEOSPF
 ip ospf message-digest-key 1 md5 7 FAKEMD5
 standby 1 authentication md5 key-string 7 FAKEHSRP
router bgp 65000
 neighbor 192.0.2.2 password 7 FAKEBGP
ntp authentication-key 1 md5 FAKENTP 7
tunnel-group 203.0.113.9 ipsec-attributes
 ikev1 pre-shared-key FAKE-ASA-PSK
 ikev2 remote-authentication pre-shared-key FAKE-ASA-IKEV2
passwd FAKEPASSWD encrypted
failover key FAKEFAILOVER
config system admin
    edit "admin"
        set password ENC FAKEENCRYPTEDBLOB==
    next
end
config vpn ipsec phase1-interface
    edit "to-hq"
        set psksecret ENC FAKEPSKBLOB==
    next
end
config system snmp community
    edit 1
        set name "FAKE-FGT-COMMUNITY"
    next
end
set system root-authentication encrypted-password "$6$FAKE$notreal" ## SECRET-DATA
set security ike policy P1 pre-shared-key ascii-text "$9$FAKEJUNOS" ## SECRET-DATA
set snmp community FAKE-JUNOS-COMMUNITY authorization read-only
set mgt-config users admin phash FAKEPANHASH
set network ike gateway GW1 authentication pre-shared-key key -AQ==FAKEPAN
enable secret sha512 $6$FAKEARISTA$notreal
password manager sha1 FAKEARUBASHA1
user admin password ciphertext FAKEAOSCX==
radius-server host 192.0.2.5 key FAKEARUBARADIUS
local-user admin password irreversible-cipher $1c$FAKEHUAWEI
snmp-agent community read FAKEHUAWEICOMM
"#;

    #[test]
    fn every_secret_kind_is_removed_and_the_keywords_stay() {
        let out = scrub(CONFIG);
        for token in [
            "$1$FAKE",
            "0123456789ABCDEF",
            "$9$FAKE.notreal",
            "0102030405",
            "FAKE-COMMUNITY",
            "FAKE-RW",
            "FAKEAUTH",
            "FAKEPRIV",
            "FAKE-RADIUS",
            "FAKE-PSK",
            "FAKEKEYSTRING",
            "FAKEOSPF",
            "FAKEMD5",
            "FAKEHSRP",
            "FAKEBGP",
            "FAKENTP",
            "FAKE-ASA-PSK",
            "FAKE-ASA-IKEV2",
            "FAKEPASSWD",
            "FAKEFAILOVER",
            "FAKEENCRYPTEDBLOB",
            "FAKEPSKBLOB",
            "$6$FAKE$notreal",
            "$9$FAKEJUNOS",
            "FAKEPANHASH",
            "-AQ==FAKEPAN",
            "$6$FAKEARISTA",
            "FAKEARUBASHA1",
            "FAKEAOSCX",
            "FAKEARUBARADIUS",
            "$1c$FAKEHUAWEI",
            "FAKEHUAWEICOMM",
            "12345",
            "FAKE-FGT-COMMUNITY",
        ] {
            assert!(!out.contains(token), "{token} survived:\n{out}");
        }
        for kept in [
            "hostname EDGE-1",
            "enable secret",
            "snmp-server community",
            "RO",
            "RW ACL-MGMT",
            "router bgp 65000",
            "set psksecret",
            "tunnel-group 203.0.113.9",
            "interface Tunnel0",
            "authorization read-only",
            "set security ike policy P1 pre-shared-key",
        ] {
            assert!(out.contains(kept), "{kept} was lost:\n{out}");
        }
        assert!(looks_clean(&out), "{out}");
        assert!(!looks_clean(CONFIG));
    }

    /// Three IOS forms that survived into a support capture.
    /// NX-OS writes a group's key on a line of its own under the group,
    /// with no `standby N` or `vrrp N` in front of it, and a MACsec key and
    /// an IOS XR interface's key are written in words none of the rules
    /// knew: each stayed in a configuration kept in the diagnostic folder,
    /// which is the folder an engineer is asked to hand over.
    #[test]
    fn a_unifi_switch_s_guest_token_is_removed() {
        let out =
            scrub("        \"guest_kicks\": 0,\n        \"guest_token\": \"0000FAKETOKEN0000\",\n");
        assert!(!out.contains("FAKETOKEN"), "{out}");
        assert!(
            out.contains("\"guest_token\": \"<removed-by-corelens>\""),
            "{out}"
        );
    }

    #[test]
    fn a_key_written_under_its_group_is_removed_too() {
        let text = "interface Vlan10\n  hsrp 10\n    authentication md5 key-string not-a-real-key-0001\n  vrrp 20\n    authentication text not-a-real-key-0002\n    authentication md5 key-string 7 not-a-real-key-0003\nkey chain K macsec\n  key 01\n    key-octet-string 7 0123456789abcdeffixture\nrouter ospf 1\n area 0\n  interface GigabitEthernet0/0/0/0\n   message-digest-key 1 md5 encrypted not-a-real-key-0004\n   authentication-key encrypted not-a-real-key-0005\n";
        let out = scrub(text);
        for secret in [
            "not-a-real-key-0001",
            "not-a-real-key-0002",
            "not-a-real-key-0003",
            "0123456789abcdeffixture",
            "not-a-real-key-0004",
            "not-a-real-key-0005",
        ] {
            assert!(!out.contains(secret), "{secret} was kept:\n{out}");
        }
        for kept in [
            "hsrp 10",
            "vrrp 20",
            "authentication md5 key-string",
            "authentication text",
            "key-octet-string",
            "message-digest-key 1 md5",
            "key chain K macsec",
        ] {
            assert!(out.contains(kept), "{kept} was lost:\n{out}");
        }
        // What names a key chain, or sets a mode, holds no secret and stays.
        let plain = "interface Vlan10\n  hsrp 10\n    authentication md5 key-chain HSRP-KEYS\n    authentication text\n  ip ospf authentication message-digest\n";
        assert_eq!(scrub(plain), plain);
    }

    #[test]
    fn snmp_hosts_and_radius_keys_are_removed_too() {
        let text = "snmp-server host 192.0.2.5 version 2c c0mmun1ty-fixture
snmp-server host 192.0.2.6 informs version 2c other-fixture udp-port 1162
snmp-server host 192.0.2.9 public-fixture
snmp-server host 192.0.2.7 version 3 auth snmpuser
radius-server host 192.0.2.7 auth-port 1812 acct-port 1813 key 7 0123456789ABCDEFFIXTURE
tacacs-server host 192.0.2.8 key 0 plain-fixture
 server-private 192.0.2.8 key 7 0123456789ABCDEFFIXTURE
 server-private 192.0.2.9 auth-port 1812 key 0 plain-fixture
";
        let out = scrub(text);
        for token in [
            "c0mmun1ty-fixture",
            "other-fixture",
            "public-fixture",
            "0123456789ABCDEFFIXTURE",
            "plain-fixture",
        ] {
            assert!(!out.contains(token), "{token} survived:\n{out}");
        }
        assert!(
            out.contains("snmp-server host 192.0.2.5 version 2c <removed-by-corelens>"),
            "{out}"
        );
        assert!(
            out.contains("<removed-by-corelens> udp-port 1162"),
            "the rest of the line stays: {out}"
        );
        // A v3 line is the older rule's: everything after `auth` goes, user included.
        assert!(
            out.contains("snmp-server host 192.0.2.7 version 3 auth <removed-by-corelens>"),
            "{out}"
        );
        assert!(out.contains("radius-server host 192.0.2.7 auth-port 1812 acct-port 1813 key 7 <removed-by-corelens>"), "{out}");
        assert!(
            out.contains(" server-private 192.0.2.8 key 7 <removed-by-corelens>"),
            "{out}"
        );
        assert!(looks_clean(&out), "{out}");
        assert!(!looks_clean(text));
    }

    /// A password or a key whose keyword is not the first word of its line,
    /// with a type digit and the value after it; a key between `crypto
    /// isakmp key 0` and the address it is for; and what a show command
    /// prints of a key chain and of a community. None of these was reached:
    /// the keyword rules begin at the start of a line, and the one that
    /// does not wants a single word after the keyword.
    #[test]
    fn a_secret_after_a_keyword_in_the_middle_of_a_line_is_removed() {
        let text = "interface Dialer1
 ppp chap password 0 fixture-ppp-0001
 ppp pap sent-username u1 password 7 0822455D0A16FIXTURE
 isis password fixture-isis-0004 level-2
 security wpa psk set-key ascii 0 fixture-wifi-0002
 server-key 0 fixture-coa-0005
crypto isakmp key 0 fixture-psk-0006 address 192.0.2.99
ip ftp password 7 0822455D0A16FIXTFTP
Key-chain OSPF:
    key 1 -- text \"fixture-chain-0003\"
Community name: fixture-comm-0007
Community Index: fixture-comm-0007
";
        let out = scrub(text);
        for token in [
            "fixture-ppp-0001",
            "0822455D0A16FIXTURE",
            "fixture-isis-0004",
            "fixture-wifi-0002",
            "fixture-coa-0005",
            "fixture-psk-0006",
            "0822455D0A16FIXTFTP",
            "fixture-chain-0003",
            "fixture-comm-0007",
        ] {
            assert!(!out.contains(token), "{token} survived:\n{out}");
        }
        // The keyword and its type stay, and so does what follows the value.
        assert!(
            out.contains(" ppp chap password 0 <removed-by-corelens>"),
            "{out}"
        );
        assert!(
            out.contains(" isis password <removed-by-corelens> level-2"),
            "{out}"
        );
        assert!(out.contains("address 192.0.2.99"), "{out}");
        // A keyword inside a longer word is not the keyword: the key's
        // number and its `md5` stay, and the rule for that line removes
        // the key itself.
        let kept = "interface Vlan10\n ip ospf message-digest-key 1 md5 7 FIXTUREKEPT\n";
        assert!(
            scrub(kept).contains("message-digest-key 1 md5 7 <removed-by-corelens>"),
            "{}",
            scrub(kept)
        );
    }

    /// The check read `level` as the secret of `enable secret level 5 5 …`
    /// once the hash was gone, and called a clean configuration unclean.
    #[test]
    fn an_enable_secret_for_a_level_is_clean_once_its_hash_is_removed() {
        let out =
            scrub("hostname SW-1\nenable secret level 5 5 $1$FAKE$notarealhashxxxxxxxxxxxxxx\n");
        assert!(!out.contains("$1$FAKE"), "{out}");
        assert!(looks_clean(&out), "{out}");
    }

    /// FortiOS writes a v1/v2c community as the name of its entry: under
    /// `config system snmp community` the community is what `set name`
    /// holds, and no keyword on that line says so. A name anywhere else is
    /// a name. The block is written as the vendor's CLI reference gives it,
    /// not from a capture.
    #[test]
    fn a_fortios_community_is_removed_where_it_is_the_name_of_its_entry() {
        let text = "config system snmp community
    edit 1
        set name \"fixture-fgt-community-0001\"
        config hosts
            edit 1
                set ip 192.0.2.10 255.255.255.255
            next
        end
        set status enable
    next
    edit 2
        set name fixture-fgt-community-0002
    next
end
config firewall address
    edit \"srv-1\"
        set name \"kept-as-a-name\"
    next
end
config system interface
    edit \"port1\"
        set alias \"uplink\"
    next
end
";
        let out = scrub(text);
        for token in ["fixture-fgt-community-0001", "fixture-fgt-community-0002"] {
            assert!(!out.contains(token), "{token} survived:\n{out}");
        }
        assert!(
            out.contains("        set name <removed-by-corelens>\n"),
            "the keyword stays: {out}"
        );
        assert!(out.contains("set ip 192.0.2.10 255.255.255.255"), "{out}");
        assert!(
            out.contains("set name \"kept-as-a-name\""),
            "a name outside that block is a name: {out}"
        );
        assert!(
            out.contains("set status enable") && out.contains("set alias \"uplink\""),
            "{out}"
        );
        assert!(
            !looks_clean(text),
            "the check sees a community left in its block"
        );
        assert!(looks_clean(&out), "{out}");
        // Line endings as they came.
        let dos = "config system snmp community\r\n    edit 1\r\n        set name \"fixture-fgt-community-0003\"\r\n    next\r\nend\r\n";
        assert_eq!(scrub(dos), "config system snmp community\r\n    edit 1\r\n        set name <removed-by-corelens>\r\n    next\r\nend\r\n");
    }

    /// FortiOS keys under words the rules did not know: an SNMPv3 user's
    /// two passwords, a manual IPsec key's two halves, an OSPF interface's
    /// key and a key chain's string. From the vendor's CLI reference, not
    /// from a capture.
    #[test]
    fn fortios_keys_under_their_other_words_are_removed() {
        let text = "config system snmp user
    edit \"fixture-user\"
        set security-level auth-priv
        set auth-proto sha256
        set auth-pwd ENC fixture-authpwd-0001==
        set priv-proto aes256
        set priv-pwd ENC fixture-privpwd-0002==
    next
end
config vpn ipsec manualkey-interface
    edit \"fixture-tunnel\"
        set authkey fixture-authkey-0003
        set enckey fixture-enckey-0004
    next
end
config router ospf
    config ospf-interface
        edit \"to-core\"
            set authentication-key ENC fixture-ospfkey-0005==
            set md5-key 1 \"fixture-md5key-0006\"
        next
    end
end
config router key-chain
    edit \"fixture-chain\"
        config key
            edit \"1\"
                set key-string ENC fixture-keystring-0007==
            next
        end
    next
end
";
        let out = scrub(text);
        for token in [
            "fixture-authpwd-0001",
            "fixture-privpwd-0002",
            "fixture-authkey-0003",
            "fixture-enckey-0004",
            "fixture-ospfkey-0005",
            "fixture-md5key-0006",
            "fixture-keystring-0007",
        ] {
            assert!(!out.contains(token), "{token} survived:\n{out}");
        }
        for kept in [
            "set security-level auth-priv",
            "set auth-proto sha256",
            "set priv-proto aes256",
            "edit \"to-core\"",
            "set auth-pwd <removed-by-corelens>",
            "set key-string <removed-by-corelens>",
        ] {
            assert!(out.contains(kept), "{kept} was lost:\n{out}");
        }
    }

    /// Junos configuration as XML (`| display xml`), from the configuration
    /// schema, not captured: a RADIUS and a TACACS+ server's secret, a
    /// root password, an IKE key, an OSPF key, an SNMPv3 user's keys. Each
    /// value goes; the element and the document stay, so the reply still
    /// reads as XML and a reader still finds every server in it.
    #[test]
    fn junos_secrets_written_as_xml_are_removed() {
        let text = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/21.4R0/junos">
    <configuration>
        <system>
            <root-authentication><encrypted-password>$6$FAKE$fixture-root-0001</encrypted-password></root-authentication>
            <radius-server>
                <name>10.255.7.245</name>
                <port>1812</port>
                <secret>$9$FAKE-fixture-radius-0002</secret>
            </radius-server>
            <tacplus-server><name>10.255.7.246</name><secret>$9$FAKE-fixture-tacacs-0003</secret><single-connection/></tacplus-server>
        </system>
        <security><ike><policy><name>P1</name><pre-shared-key><ascii-text>$9$FAKE-fixture-ike-0004</ascii-text></pre-shared-key></policy></ike></security>
        <protocols><ospf><area><name>0.0.0.0</name><interface><name>ge-0/0/0.0</name><authentication><md5><name>1</name><key>$9$FAKE-fixture-ospf-0005</key></md5></authentication></interface></area></ospf></protocols>
        <snmp><v3><usm><local-engine><user><name>fixture-user</name><authentication-sha><authentication-key>$9$FAKE-fixture-auth-0006</authentication-key></authentication-sha><privacy-aes128><privacy-key>$9$FAKE-fixture-priv-0007</privacy-key></privacy-aes128></user></local-engine></usm></v3></snmp>
    </configuration>
</rpc-reply>"#;
        let out = scrub(text);
        for token in [
            "fixture-root-0001",
            "fixture-radius-0002",
            "fixture-tacacs-0003",
            "fixture-ike-0004",
            "fixture-ospf-0005",
            "fixture-auth-0006",
            "fixture-priv-0007",
        ] {
            assert!(!out.contains(token), "{token} survived:\n{out}");
        }
        assert!(looks_clean(&out), "{out}");
        assert!(
            out.contains("<secret>&lt;removed-by-corelens&gt;</secret>"),
            "{out}"
        );
        let servers = crate::readers::junos::aaa_servers(&out);
        assert_eq!(
            servers
                .iter()
                .map(|s| s["address"].as_str().unwrap_or(""))
                .collect::<Vec<_>>(),
            ["10.255.7.245", "10.255.7.246"],
            "the scrubbed reply is still XML"
        );
    }

    /// The hex of every live IPsec SA key in `diagnose vpn tunnel list`.
    /// The tunnel lines are a FortiGate 60F's on 7.6.8; the `dec:`/`enc:`
    /// lines of an established SA are reconstructed from Fortinet's
    /// documentation, the lab's tunnels being down when captured.
    const TUNNEL_LIST: &str = include_str!(
        "../../corelens-discover/fixtures/fortigate_site/diagnose_vpn_tunnel_list.txt"
    );
    const TUNNEL_KEYS: [&str; 4] = [
        "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
        "00112233445566778899aabbccddeeff00112233",
        "fedcba98765432100123456789abcdef",
        "ffeeddccbbaa99887766554433221100",
    ];

    #[test]
    fn the_keys_of_a_fortigate_s_ipsec_sas_are_removed() {
        assert!(!looks_clean(TUNNEL_LIST), "a key in the clear is not clean");
        let out = scrub(TUNNEL_LIST);
        for key in TUNNEL_KEYS {
            assert!(!out.contains(key), "{key} survived:\n{out}");
        }
        assert!(looks_clean(&out), "{out}");
        for kept in [
            "dec: spi=8e5f1c2a esp=aes key=16 <removed-by-corelens>",
            "ah=sha256 key=32 <removed-by-corelens>",
            "proxyid=LAB-TUN1 proto=0 sa=1 ref=2 serial=1",
            "dec:pkts/bytes=12/1008, enc:pkts/bytes=12/1488",
            "name=LAB-TUN1 ver=2 serial=1",
        ] {
            assert!(out.contains(kept), "{kept} was lost:\n{out}");
        }
        assert_eq!(out.lines().count(), TUNNEL_LIST.lines().count());
    }

    /// A password in clear may hold spaces, and IOS takes the rest of the
    /// line as the password; a stored form is the one word after its type.
    #[test]
    fn a_clear_password_with_spaces_goes_whole() {
        for line in [
            "username bob password 0 made up words",
            "username bob privilege 15 secret 0 made up words",
            "username bob password made up words",
            "enable password 0 made up words",
        ] {
            let out = scrub(line);
            for word in ["made", "up", "words"] {
                assert!(!out.contains(word), "{word} survived: {out}");
            }
        }
        assert_eq!(
            scrub("username lab privilege 15 secret 5 $1$fixt$fixturefixture"),
            "username lab privilege 15 secret 5 <removed-by-corelens>"
        );
        assert_eq!(
            scrub("username admin password 5 $5$fixt$fixture role network-admin"),
            "username admin password 5 <removed-by-corelens> role network-admin"
        );
        assert_eq!(
            scrub("username admin secret sha512 $6$fixt$fixture"),
            "username admin secret sha512 <removed-by-corelens>"
        );
    }

    /// A description is prose, but a type digit and a value after a
    /// password's keyword are a stored form wherever they stand.
    #[test]
    fn a_typed_secret_in_a_description_is_removed() {
        let out = scrub(" description password 7 0822455D0A16\n");
        assert_eq!(out, " description password 7 <removed-by-corelens>\n");
        for plain in [
            " description Password reset kiosk\n",
            " description secret garden link\n",
            " description the key closet\n",
        ] {
            assert_eq!(scrub(plain), plain);
        }
    }

    /// The community after a trap host's address and its version, with the
    /// keywords shortened as IOS takes them.
    #[test]
    fn a_trap_host_s_community_after_a_shortened_version_is_removed() {
        for line in [
            "snmp-server host 192.0.2.1 vers 2c FIXTURE-COMM",
            "snmp-server host 192.0.2.1 ver 1 FIXTURE-COMM",
            "snmp-server host 192.0.2.1 inf vers 2c FIXTURE-COMM udp-port 1162",
            "snmp-server host 192.0.2.1 tr ve 2c FIXTURE-COMM",
        ] {
            assert!(!looks_clean(line), "{line} is taken for clean");
            let out = scrub(line);
            assert!(!out.contains("FIXTURE-COMM"), "{out}");
            assert!(looks_clean(&out), "{out}");
        }
    }

    /// `show configuration snmp` prints the communities without the
    /// `snmp {` around them; one is still known by its `authorization` or
    /// its `clients`. A community of routes has neither, and stays.
    #[test]
    fn a_junos_community_shown_without_its_snmp_block_is_removed() {
        let shown = "location \"lab\";\ncommunity FIXTURE-JCOMM {\n    authorization read-only;\n    clients {\n        192.0.2.0/24;\n    }\n}\ncommunity \"FIXTURE-QUOTED\" {\n    clients {\n        192.0.2.0/24;\n    }\n}\n";
        assert!(!looks_clean(shown), "a community in the clear is not clean");
        let out = scrub(shown);
        assert!(
            !out.contains("FIXTURE-JCOMM") && !out.contains("FIXTURE-QUOTED"),
            "{out}"
        );
        assert!(looks_clean(&out), "{out}");
        let routes = "community CUST-EXPORT {\n    members 65000:100;\n}\n";
        assert_eq!(scrub(routes), routes);
        assert!(looks_clean(routes));
    }

    #[test]
    fn a_configuration_with_no_secrets_is_left_alone() {
        let text = "hostname SW-1\ninterface GigabitEthernet1/0/1\n description uplink\n switchport mode trunk\nip route 0.0.0.0 0.0.0.0 192.0.2.1\n";
        assert_eq!(scrub(text), text);
    }

    /// A value with spaces goes whole: in quotes where one word is expected,
    /// and to the end of the line where the device takes the rest of it.
    #[test]
    fn a_value_with_spaces_leaves_none_of_its_words() {
        for (line, kept) in [
            (
                " ppp chap password 0 fake two words",
                " ppp chap password 0 <removed-by-corelens>",
            ),
            (
                " password 0 fake two words",
                " password 0 <removed-by-corelens>",
            ),
            (
                "wpa-passphrase \"fake pass phrase\"",
                "wpa-passphrase <removed-by-corelens>",
            ),
            (
                "set snmp community \"fake comm string\" authorization read-only",
                "set snmp community <removed-by-corelens> authorization read-only",
            ),
            (
                "snmp-server community \"fake comm\" operator",
                "snmp-server community <removed-by-corelens> operator",
            ),
        ] {
            assert_eq!(scrub(line).trim_end(), kept);
        }
    }

    #[test]
    fn a_secret_in_a_less_common_line_is_removed() {
        for (line, secret) in [
            (
                "ip ospf message-digest-key 1 md5 7 00FAKEDIGEST",
                "00FAKEDIGEST",
            ),
            (
                " area 0 virtual-link 192.0.2.1 message-digest-key 1 md5 fake-vlink-key",
                "fake-vlink-key",
            ),
            (" ip nhrp authentication fakenhrp", "fakenhrp"),
            ("vtp password fake-vtp-pass", "fake-vtp-pass"),
            (" glbp 1 authentication text fake-glbp", "fake-glbp"),
            (
                "ntp authentication-key 5 hmac-sha2-256 fake-ntp-key",
                "fake-ntp-key",
            ),
            (
                "no snmp-server community fake-comm-1 group network-operator",
                "fake-comm-1",
            ),
            (
                "set groups SNMP snmp community fake-comm-2 authorization read-only",
                "fake-comm-2",
            ),
            ("SW1#snmp-server community fake-comm-3 RO", "fake-comm-3"),
        ] {
            let clean = scrub(line);
            assert!(!clean.contains(secret), "{line}: {clean}");
            assert!(looks_clean(&clean), "{clean}");
        }
    }

    /// A route's community is routing policy, not a password.
    #[test]
    fn a_junos_route_community_is_left_alone() {
        let line = "set policy-options community CUSTOMER members 65000:100";
        assert_eq!(scrub(line), line);
    }
}
