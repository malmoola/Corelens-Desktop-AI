//! Secrets out of a configuration before it is kept anywhere (the spec's
//! non-negotiable). Every kind the spec lists and the ones each
//! vendor adds: enable and username secrets, SNMP communities, pre-shared
//! keys, key-strings, `set password` / `set psksecret` (FortiOS), tunnel-group
//! keys (ASA), and the hashed forms Junos, EOS, NX-OS, PAN-OS and ArubaOS
//! write. The replacement says what was there, so a diff still shows a
//! secret changed without showing either value.

use std::sync::OnceLock;

use regex::Regex;

/// (pattern, replacement) pairs, applied line by line. Each pattern keeps
/// the keyword and removes the value that follows it.
fn rules() -> &'static [(Regex, &'static str)] {
    static RULES: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    RULES.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a fixed regex");
        vec![
            // What a show command prints of a key chain and of a community,
            // which no configuration keyword announces. Before the rule
            // below, which would read `--` as the value.
            (r(r#"(?m)^(\s*key \d+ -- text) .*$"#), "$1 <removed-by-corelens>"),
            (r(r"(?mi)^(\s*Community (?:name|Index|SecurityName):) *\S.*$"), "$1 <removed-by-corelens>"),
            // A password, secret or key wherever its keyword stands in the
            // line, when a type digit and a value follow it: `ppp chap
            // password 0 …`, `ppp pap sent-username U password 7 …`,
            // `ip ftp password 7 …`, `security wpa psk set-key ascii 0 …`,
            // `server-key 0 …`, `crypto isakmp key 0 … address A`. The
            // keyword and its digit are kept. The keyword is a word of its
            // own (`message-digest-key 1 md5` is not `key 1 md5`), and a
            // key's number in its chain (`key 1`) has nothing after it.
            (r(r"(?m)^(.*?(?:^|\s)(?:password|secret|key|server-key|set-key(?: ascii| hex)?) \d) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            (r(r"(?m)^(\s*isis password) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            // Cisco IOS / IOS-XE / NX-OS / XR
            (r(r"(?m)^(\s*enable (?:secret|password)(?: level \d+)?(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*username \S+(?: privilege \d+)? (?:secret|password)(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*snmp-server community) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            (r(r"(?m)^(\s*snmp-server (?:host|user) .*?(?:auth|priv|md5|sha)) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*(?:tacacs-server|radius-server) key(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            // The community after a v1/v2c trap host, and the key on a
            // server line — forms the rules above did not reach.
            (r(r"(?m)^(\s*snmp-server host \S+(?: (?:informs|traps|vrf \S+|udp-port \d+))* version (?:1|2c)) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            (r(r"(?m)^(\s*snmp-server host \S+(?: (?:informs|traps|vrf \S+))*) \S+$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*(?:radius-server|tacacs-server) host .*? key(?: \d)?) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            (r(r"(?m)^(\s*server-private .*? key(?: \d)?) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            (r(r"(?m)^(\s*key(?: \d)?) (?:7 )?\S+$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*key-string(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*crypto isakmp key) \S+( .*)$"), "$1 <removed-by-corelens>$2"),
            (r(r"(?m)^(\s*pre-shared-key(?: local| remote)?(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*(?:ip )?ospf (?:authentication-key|message-digest-key \d+ md5)(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*neighbor \S+ password(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*(?:standby|vrrp) \d+ authentication(?: (?:md5 key-string|text))?(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*(?:ntp|tunnel) (?:authentication-key \d+ md5|key)(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            // A group's key on a line of its own under the group, as NX-OS
            // writes it (no `standby N` or `vrrp N` in front), a MACsec
            // key, and an interface's key as IOS XR writes it. Each asks
            // for a value: `authentication md5 key-chain NAME` names a
            // chain and `authentication text` alone sets a mode.
            (r(r"(?m)^(\s*authentication md5 key-string(?: \d)?) \S.*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*authentication text) \S.*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*key-octet-string(?: \d)?) \S.*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*message-digest-key \d+ md5(?: encrypted| clear)?(?: \d)?) \S.*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*authentication-key(?: encrypted| clear)?(?: \d)?) \S.*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*password(?: \d)?) \S+$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*secret(?: \d)?) \S+$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*wpa-psk(?: ascii| hex)?(?: \d)?) .*$"), "$1 <removed-by-corelens>"),
            // ASA
            (r(r"(?m)^(\s*(?:ikev1 |ikev2 )?(?:pre-shared-key|local-authentication pre-shared-key|remote-authentication pre-shared-key)) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*passwd(?: \S+)?) \S+ encrypted$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*(?:aaa-server \S+ \(\S+\) host \S+|ldap-login-password|failover key)) .*$"), "$1 <removed-by-corelens>"),
            // FortiOS
            (r(r#"(?m)^(\s*set (?:password|passwd|psksecret|secret|key|auth-password-l1|auth-password-l2|priv-password|community|private-key|passphrase|auth-password|presharedkey|psk|wpa|ppk-secret|secondary-secret|tertiary-secret|ipsec-key|radius-secret|ha-mgmt-password|admin-password)) .*$"#), "$1 <removed-by-corelens>"),
            // An SNMPv3 user's two passwords, a manual IPsec key's two
            // halves, an OSPF interface's key (with its number, where it
            // has one) and a key chain's string.
            (r(r#"(?m)^(\s*set (?:auth-pwd|priv-pwd|authkey|enckey|authentication-key|key-string|md5-key)) .*$"#), "$1 <removed-by-corelens>"),
            (r(r#"(?m)^(\s*set \S*(?:password|secret|psk|community)\S*) .*$"#), "$1 <removed-by-corelens>"),
            // Junos
            (r(r"(?m)^(\s*set snmp community) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            (r(r#"(?m)^(\s*(?:encrypted-password|plain-text-password-value|pre-shared-key (?:ascii-text|hexadecimal)|authentication-key|key \d+ secret|secret|md5 \d+ key|community \S+)) .*$"#), "$1 <removed-by-corelens>"),
            (r(r#"(?m)(secret|authentication-key|ascii-text|hexadecimal|encrypted-password) "\$\d\$[^"]*"(?: ## SECRET-DATA)?"#), "$1 <removed-by-corelens>"),
            // The same values in Junos's XML (`| display xml`): the
            // element's text goes, written so the reply is still XML that
            // reads back as the marker. A key with elements inside it is
            // not a value.
            (
                r(r"(<(?:secret|simple-password|encrypted-password|plain-text-password-value|ascii-text|hexadecimal|authentication-key|privacy-key|authentication-password|privacy-password|key|pre-shared-key|shared-secret)(?:\s[^>]*)?>)[^<]+(</[^>]+>)"),
                "${1}&lt;removed-by-corelens&gt;${2}",
            ),
            // PAN-OS (set format)
            (r(r"(?m)^(.*\b(?:phash|password|pre-shared-key|key|secret|community|auth-password|priv-password)) \S+$"), "$1 <removed-by-corelens>"),
            // Arista EOS
            (r(r"(?m)^(\s*(?:enable|username \S+) (?:secret|password) (?:sha512|md5|0|7)) .*$"), "$1 <removed-by-corelens>"),
            // ArubaOS-Switch / AOS-CX
            (r(r"(?m)^(\s*(?:password (?:manager|operator)|user \S+ password|password) (?:sha1|sha256|plaintext|ciphertext)) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*(?:radius-server|tacacs-server) host \S+ key) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*snmp(?:v3)?-server (?:community|user) \S+.*?(?:auth|priv) \S+) .*$"), "$1 <removed-by-corelens>"),
            // Huawei / Comware
            (r(r"(?m)^(.*\b(?:password|authentication-mode|pre-shared-key|key|community) (?:cipher|simple|irreversible-cipher|hash)) .*$"), "$1 <removed-by-corelens>"),
            (r(r"(?m)^(\s*snmp-agent community (?:read|write)) \S+(.*)$"), "$1 <removed-by-corelens>$2"),
            // A UniFi switch's `mca-dump`: the guest portal's token.
            (r(r#"("guest_token": )"[^"]*""#), "$1\"<removed-by-corelens>\""),
        ]
    })
}

/// What stands where a secret was.
const REMOVED: &str = "<removed-by-corelens>";

/// A configuration with its secrets removed.
pub fn scrub(text: &str) -> String {
    let mut out = text.to_string();
    for (re, rep) in rules() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    // From the last to the first, so the places still to do stay put.
    for value in fortios_community_values(&out).into_iter().rev() {
        out.replace_range(value, REMOVED);
    }
    // The keys a FortiGate's IPsec SAs encrypt with now, which its tunnel
    // list prints after `key=`.
    corelens_discover::fortigate_ipsec::mask_sa_keys(&out)
}

/// Where FortiOS has written a v1/v2c community, as byte ranges of the
/// values. It is the name of its entry: under `config system snmp
/// community`, what `set name` holds. No keyword on that line says so,
/// and `set name` anywhere else is an ordinary name, so the block is
/// followed: a `config` inside it (the hosts of an entry) goes one deeper
/// and its `end` comes back, and only a name directly under the block is
/// a community.
fn fortios_community_values(text: &str) -> Vec<std::ops::Range<usize>> {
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

/// True when nothing that looks like a secret survived the scrub — the
/// check a test runs over every fixture, and the collector runs before a
/// configuration is written anywhere.
pub fn looks_clean(text: &str) -> bool {
    // The optional `5` / `7` / `9` before a Cisco value is the encryption type, not the secret.
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?mi)^\s*(?:enable secret(?: level \d+)?|snmp-server community|snmp-server host \S+(?: \S+)*? version (?:1|2c)|(?:radius-server|tacacs-server) host .*? key(?: \d)?|server-private .*? key(?: \d)?|set password|set psksecret|pre-shared-key|key-string|tunnel-group .* key|encrypted-password)(?: \d)? (\S+)").expect("a fixed regex"));
    let survivor = re
        .captures_iter(text)
        .any(|c| !c[1].starts_with("<removed-by-corelens>"));
    let community = fortios_community_values(text)
        .into_iter()
        .any(|value| &text[value] != REMOVED);
    !survivor
        && !community
        && !corelens_discover::fortigate_ipsec::holds_sa_key(text)
        && !text.contains("$9$")
        && !text.contains("$1$")
        && !text.contains("$5$")
        && !text.contains("$8$")
        && !text.contains("$6$")
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_configuration_with_no_secrets_is_left_alone() {
        let text = "hostname SW-1\ninterface GigabitEthernet1/0/1\n description uplink\n switchport mode trunk\nip route 0.0.0.0 0.0.0.0 192.0.2.1\n";
        assert_eq!(scrub(text), text);
    }
}
