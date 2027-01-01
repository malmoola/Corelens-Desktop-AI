//! The live keys a FortiGate prints for its IPsec SAs.
//!
//! `diagnose vpn tunnel list` gives, under each established SA, a `dec:`
//! and an `enc:` line naming the cipher and its key, and below each the
//! integrity algorithm and its key: `esp=aes key=16 <hex>`,
//! `ah=sha1 key=20 <hex>`. Those are the keys the traffic is encrypted
//! with now, not a configured secret; nothing that keeps or passes on a
//! reply may hold them. The key's length after `key=` stays (it says
//! which cipher strength is in use); the hex goes, and so does any line of
//! bare hex that carries a long key on.
//!
//! The tunnel and SA lines around them are a FortiGate 60F's on 7.6.8.
//! The `dec:`/`enc:` lines of an established SA are written from
//! Fortinet's documentation: the lab's tunnels were down when captured.

use std::sync::OnceLock;

use regex::Regex;

/// What stands where a key was: the same words every scrub in the
/// application leaves.
pub const REMOVED: &str = "<removed-by-corelens>";

/// `key=<length> <hex>`, and any following line that is hex alone.
fn key_value() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?m)(\bkey=\d+)[ \t]+[0-9A-Fa-f]{8,}(?:[ \t]*\r?\n[ \t]+[0-9A-Fa-f]{16,}[ \t]*\r?$)*",
        )
        .expect("a fixed regex")
    })
}

/// An IKE SA's keys as `diagnose vpn ike gateway list` prints them:
/// `key: <hex>-<hex>` for IKEv1, `SK_ei: <hex>-<hex>` for IKEv2; a debug
/// prints the length before the colon (`key 16:<hex>`, `SK_ei 32:<hex>`).
fn ike_key_value() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b((?:key|sk_[a-z]+)(?:[ \t]+\d{1,4})?[ \t]*:[ \t]*)[0-9a-f]{8,}(?:-[0-9a-f]+)*",
        )
        .expect("a fixed regex")
    })
}

/// The same SAs' keys as `get vpn ipsec tunnel details` prints them, after
/// the algorithm: `enc: aes-cb <hex>`, `auth: sha1 <hex>`. Written from
/// Fortinet's documentation.
fn detail_key_value() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?mi)^([ \t]*(?:enc|dec|auth)[ \t]*:[ \t]*[a-z][a-z0-9_-]*[ \t]+)[0-9a-f]{16,}(?:[ -][0-9a-f]+)*",
        )
        .expect("a fixed regex")
    })
}

/// The text with every SA key's hex removed. Line ends are kept, so a line
/// number means the same before and after.
pub fn mask_sa_keys(text: &str) -> String {
    let text =
        ike_key_value().replace_all(text, |c: &regex::Captures| format!("{}{REMOVED}", &c[1]));
    let text =
        detail_key_value().replace_all(&text, |c: &regex::Captures| format!("{}{REMOVED}", &c[1]));
    key_value()
        .replace_all(&text, |c: &regex::Captures| {
            let mut out = String::new();
            for (n, line) in c[0].split('\n').enumerate() {
                if n == 0 {
                    out.push_str(&c[1]);
                    out.push(' ');
                } else {
                    // A carried-on line keeps its own indent.
                    out.push('\n');
                    out.extend(line.chars().take_while(|ch| *ch == ' ' || *ch == '\t'));
                }
                out.push_str(REMOVED);
                if line.ends_with('\r') {
                    out.push('\r');
                }
            }
            out
        })
        .into_owned()
}

/// Whether an SA key's hex is still in the text.
pub fn holds_sa_key(text: &str) -> bool {
    key_value().is_match(text)
        || ike_key_value().is_match(text)
        || detail_key_value().is_match(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = include_str!("../fixtures/fortigate_site/diagnose_vpn_tunnel_list.txt");

    #[test]
    fn each_key_goes_and_its_length_and_algorithm_stay() {
        assert!(holds_sa_key(LIST));
        let out = mask_sa_keys(LIST);
        assert!(!holds_sa_key(&out), "{out}");
        assert!(out.contains("  dec: spi=8e5f1c2a esp=aes key=16 <removed-by-corelens>\n"));
        assert!(out.contains("       ah=sha1 key=20 <removed-by-corelens>\n"));
        assert!(out.contains("  enc: spi=4d3c2b1a esp=aes key=32 <removed-by-corelens>\n"));
        assert!(out.contains("       ah=sha256 key=32 <removed-by-corelens>\n"));
        assert_eq!(out.lines().count(), LIST.lines().count());
        // Every other line is as it was.
        for (a, b) in LIST.lines().zip(out.lines()) {
            if !a.contains("key=") {
                assert_eq!(a, b);
            }
        }
    }

    /// A key printed over two lines: the carried-on hex goes too, and the
    /// line count stays.
    #[test]
    fn a_key_carried_on_to_the_next_line_goes_whole() {
        let text = "  dec: spi=0a0b0c0d esp=aes key=32 0123456789abcdef0123456789abcdef\r\n       0123456789abcdef0123456789abcdef\r\n       ah=sha256 key=32 fedcba9876543210fedcba9876543210\r\n  dec:pkts/bytes=0/0\r\n";
        let out = mask_sa_keys(text);
        assert_eq!(
            out,
            "  dec: spi=0a0b0c0d esp=aes key=32 <removed-by-corelens>\r\n       <removed-by-corelens>\r\n       ah=sha256 key=32 <removed-by-corelens>\r\n  dec:pkts/bytes=0/0\r\n"
        );
        assert!(!holds_sa_key(&out));
    }

    /// Written from Fortinet's documentation, with invented values.
    #[test]
    fn an_ike_sa_s_keys_go_too() {
        let text = "  proposal: aes128-sha256\n  key: 0123456789abcdef-0123456789abcdef\n  SK_ei: 00112233445566778899aabbccddeeff-0011223344556677\n  lifetime/rekey: 86400/85000\n";
        assert!(holds_sa_key(text));
        assert_eq!(
            mask_sa_keys(text),
            "  proposal: aes128-sha256\n  key: <removed-by-corelens>\n  SK_ei: <removed-by-corelens>\n  lifetime/rekey: 86400/85000\n"
        );
        assert!(!holds_sa_key(&mask_sa_keys(text)));
        // As the daemon's debug prints them, from the vendor's description.
        let text = "ike 0:LAB:1: ISAKMP SA 0011/2233 key 16:0123456789ABCDEF0123456789ABCDEF\nike 0:LAB:1: IKE SA 0011/2233 SK_ei 32:0123456789ABCDEF0123456789ABCDEF\n";
        assert_eq!(
            mask_sa_keys(text),
            "ike 0:LAB:1: ISAKMP SA 0011/2233 key 16:<removed-by-corelens>\nike 0:LAB:1: IKE SA 0011/2233 SK_ei 32:<removed-by-corelens>\n"
        );
    }

    /// Written from Fortinet's documentation, with invented values.
    #[test]
    fn the_keys_of_a_tunnel_s_details_go_too() {
        let text = "  inbound\n    spi: 0a0b0c0d\n    enc:  aes-cb  00112233445566778899aabbccddeeff\n    auth:   sha1  00112233445566778899aabbccddeeff00112233\n";
        assert!(holds_sa_key(text));
        let out = mask_sa_keys(text);
        assert_eq!(out, "  inbound\n    spi: 0a0b0c0d\n    enc:  aes-cb  <removed-by-corelens>\n    auth:   sha1  <removed-by-corelens>\n");
        assert!(!holds_sa_key(&out));
    }

    #[test]
    fn what_holds_no_key_is_left_alone() {
        for text in [
            "proxyid=TUN proto=0 sa=1 ref=2 serial=1\n",
            "  SA:  ref=3 options=10226 type=00 soft=0 mtu=1438\n",
            "set key=value\n",
            "dec: spi=0a0b0c0d esp=aes key=16 <removed-by-corelens>\n",
        ] {
            assert_eq!(mask_sa_keys(text), text);
            assert!(!holds_sa_key(text), "{text}");
        }
    }
}
