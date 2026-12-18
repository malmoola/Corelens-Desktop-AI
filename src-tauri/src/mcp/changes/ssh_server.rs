//! What Cisco IOS's `show ip ssh` says of the device's SSH server, and
//! which `ip ssh` lines of a change it confirms.
//!
//! Some `ip ssh` settings are not printed in the running configuration at
//! the value IOS takes as its default (`ip ssh dh min size 2048` on a
//! release whose default is 2048): such a line took effect, and only
//! `show ip ssh` says so. The reply is read here field by field, so a
//! verify read of it is compared fact by fact rather than left to the
//! engineer, and a line the running configuration does not print can be
//! confirmed by it.
//!
//! **Built from documentation.** The reply's wording is taken from Cisco's
//! Secure Shell configuration guides and the `show ip ssh` examples of the
//! IOS Security Command Reference (IOS 15 and IOS XE), not from a device's
//! capture: [`verified_against_hardware`] says so until a capture replaces
//! the fixtures below. A line it does not know is left out, never guessed.

use super::diff;

/// Whether this reader has met a device's own reply. It has not: it was
/// written from Cisco's documented examples.
#[cfg_attr(not(test), allow(dead_code))]
pub fn verified_against_hardware() -> bool {
    false
}

/// The fields of a `show ip ssh` reply, by the names the comparison shows.
pub const FIELDS: [&str; 14] = [
    "enabled",
    "version",
    "authentication methods",
    "authentication publickey algorithms",
    "hostkey algorithms",
    "encryption algorithms",
    "mac algorithms",
    "kex algorithms",
    "authentication timeout",
    "authentication retries",
    "dh minimum",
    "key name",
    "modulus",
    "public key",
];

/// A `show ip ssh` reply read: each field the reply gave, by its name in
/// [`FIELDS`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshServer {
    pub fields: Vec<(&'static str, String)>,
}

impl SshServer {
    pub fn get(&self, field: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, v)| v.as_str())
    }

    fn set(&mut self, field: &'static str, value: &str) {
        let value = value.trim().to_string();
        if value.is_empty() {
            return;
        }
        match self.fields.iter_mut().find(|(f, _)| *f == field) {
            Some(slot) => slot.1 = value,
            None => self.fields.push((field, value)),
        }
    }
}

/// A list as IOS prints it (`aes256-ctr,aes192-ctr`) or as it is typed
/// (`aes256-ctr aes192-ctr`), in one form: commas, no spaces, in order.
fn list(text: &str) -> String {
    text.split([',', ' '])
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

/// The number at the start of `text` (`60 secs`, `2048 bits`).
fn number(text: &str) -> Option<String> {
    let n: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    (!n.is_empty()).then_some(n)
}

/// A public key as the comparison shows it: its two ends, enough to tell
/// one key from another without a screen of base64.
fn short_key(key: &str) -> String {
    if key.len() <= 32 {
        return key.to_string();
    }
    format!("{}…{}", &key[..16], &key[key.len() - 16..])
}

/// The reply read, or `None` where it is not a `show ip ssh` reply (it has
/// no line saying whether SSH is enabled).
pub fn read(output: &str) -> Option<SshServer> {
    let mut s = SshServer::default();
    let mut seen = false;
    let mut key_body = false;
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        // `SSH Enabled - version 2.0`, `SSH Disabled - version 1.99`.
        if let Some(rest) = lower
            .strip_prefix("ssh enabled")
            .map(|r| ("yes", r))
            .or_else(|| lower.strip_prefix("ssh disabled").map(|r| ("no", r)))
        {
            seen = true;
            s.set("enabled", rest.0);
            if let Some(v) = rest.1.split("version").nth(1) {
                s.set("version", v);
            }
            continue;
        }
        // The key's own lines follow its label; one beginning `ssh-rsa`
        // is the key, the rest of its body is wrapped after it.
        if key_body {
            if let Some(k) = line.strip_prefix("ssh-rsa ") {
                s.set(
                    "public key",
                    &short_key(k.split_whitespace().next().unwrap_or("")),
                );
                key_body = false;
                continue;
            }
        }
        // `Authentication timeout: 120 secs; Authentication retries: 3`.
        if lower.starts_with("authentication timeout:") {
            for part in line.split(';') {
                let (label, value) = part.split_once(':').unwrap_or((part, ""));
                match label.trim().to_ascii_lowercase().as_str() {
                    "authentication timeout" => {
                        if let Some(n) = number(value) {
                            s.set("authentication timeout", &n);
                        }
                    }
                    "authentication retries" => {
                        if let Some(n) = number(value) {
                            s.set("authentication retries", &n);
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        let label = label.trim().to_ascii_lowercase();
        match label.as_str() {
            "authentication methods" => s.set("authentication methods", &list(value)),
            "authentication publickey algorithms" => {
                s.set("authentication publickey algorithms", &list(value))
            }
            "hostkey algorithms" => s.set("hostkey algorithms", &list(value)),
            "encryption algorithms" => s.set("encryption algorithms", &list(value)),
            "mac algorithms" => s.set("mac algorithms", &list(value)),
            "kex algorithms" => s.set("kex algorithms", &list(value)),
            "minimum expected diffie hellman key size" => {
                if let Some(n) = number(value) {
                    s.set("dh minimum", &n);
                }
            }
            "modulus size" => {
                if let Some(n) = number(value) {
                    s.set("modulus", &n);
                }
            }
            _ if label.starts_with("ios keys in secsh format") => {
                s.set("key name", value);
                key_body = true;
            }
            _ => {}
        }
    }
    seen.then_some(s)
}

/// What an `ip ssh` line (or a key made) of a change sets in a `show ip
/// ssh` reply: each field it moves, with the value it should then read
/// where the line says it, `None` where the line moves the field to a value
/// it does not name (a key made, a setting taken back to its default).
pub fn wanted(line: &str) -> Vec<(&'static str, Option<String>)> {
    let t = line.trim();
    let (no, t) = match t.strip_prefix("no ") {
        Some(rest) => (true, rest.trim()),
        None => (false, t),
    };
    let w: Vec<&str> = t.split_whitespace().collect();
    let lower: Vec<String> = w.iter().map(|x| x.to_ascii_lowercase()).collect();
    let l: Vec<&str> = lower.iter().map(String::as_str).collect();
    let rest = |from: usize| w.get(from..).map(|r| r.join(" ")).unwrap_or_default();
    let value = |v: Option<String>| if no { None } else { v };
    let key_moves =
        |name: Option<String>| vec![("key name", name), ("modulus", None), ("public key", None)];
    match l[..] {
        ["ip", "ssh", "version", v, ..] => vec![(
            "version",
            value(match v {
                "2" => Some("2.0".into()),
                "1" => Some("1.5".into()),
                _ => None,
            }),
        )],
        ["ip", "ssh", "time-out", n, ..] => {
            vec![("authentication timeout", value(Some(n.to_string())))]
        }
        ["ip", "ssh", "authentication-retries", n, ..] => {
            vec![("authentication retries", value(Some(n.to_string())))]
        }
        ["ip", "ssh", "dh", "min", "size", n, ..] => {
            vec![("dh minimum", value(Some(n.to_string())))]
        }
        ["ip", "ssh", "rsa", "keypair-name", ..] if w.len() > 4 => {
            key_moves(value(Some(w[4].to_string())))
        }
        ["ip", "ssh", "server", "algorithm", kind, ..] => {
            let field = match kind {
                "encryption" => "encryption algorithms",
                "mac" => "mac algorithms",
                "kex" => "kex algorithms",
                "hostkey" => "hostkey algorithms",
                "publickey" => "authentication publickey algorithms",
                "authentication" => "authentication methods",
                _ => return Vec::new(),
            };
            vec![(field, value(Some(list(&rest(5)))))]
        }
        // A key made under the name SSH uses is a new key there: its
        // modulus and its public key move.
        ["crypto", "key", "generate", "rsa", ..] if !no => {
            vec![("modulus", None), ("public key", None)]
        }
        _ => Vec::new(),
    }
}

/// Whether `after`, read after the change, confirms `line`: `Some(true)`
/// where every value the line names is what the reply reads, `Some(false)`
/// where one is not, `None` where the line names no value this reply
/// shows.
pub fn confirms(after: &SshServer, line: &str) -> Option<bool> {
    let named: Vec<(&str, String)> = wanted(line)
        .into_iter()
        .filter_map(|(f, v)| v.map(|v| (f, v)))
        .collect();
    if named.is_empty() {
        return None;
    }
    Some(
        named
            .iter()
            .all(|(f, v)| after.get(f).is_some_and(|a| a.eq_ignore_ascii_case(v))),
    )
}

/// Whether the field `field` moving is what the change's `pushed` lines
/// set out to do, and to the value `after` reads.
pub fn expected(field: &str, after: Option<&str>, pushed: &[String]) -> bool {
    let mut want: Option<Option<String>> = None;
    for line in diff::configuration_lines(pushed)
        .into_iter()
        .map(|l| l.as_str())
        .chain(
            pushed
                .iter()
                .map(String::as_str)
                .filter(|l| diff::outside_running(l)),
        )
    {
        for (f, v) in wanted(line) {
            if f == field {
                want = Some(v);
            }
        }
    }
    match want {
        None => false,
        Some(None) => true,
        Some(Some(v)) => after.is_some_and(|a| a.eq_ignore_ascii_case(&v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reconstructed from the `show ip ssh` examples of Cisco's Secure Shell
    // configuration guide for IOS 15 and the IOS Security Command
    // Reference; not a device's capture. Names and keys are made up.
    const BEFORE: &str = "SSH Enabled - version 2.0\nAuthentication methods:publickey,keyboard-interactive,password\nAuthentication Publickey Algorithms:x509v3-ssh-rsa,ssh-rsa\nHostkey Algorithms:x509v3-ssh-rsa,ssh-rsa\nEncryption Algorithms:aes128-ctr,aes192-ctr,aes256-ctr,aes128-cbc,3des-cbc,aes192-cbc,aes256-cbc\nMAC Algorithms:hmac-sha1,hmac-sha1-96\nKEX Algorithms:diffie-hellman-group-exchange-sha1,diffie-hellman-group14-sha1\nAuthentication timeout: 60 secs; Authentication retries: 3\nMinimum expected Diffie Hellman key size : 2048 bits\nIOS Keys in SECSH format(ssh-rsa, base64 encoded): ACCESS-SW1.example.test\nModulus Size : 1024 bits\nssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAAgQFIXTUREFIXTUREFIXTUREoldkeyoldkeyoldkey1\n";
    const AFTER: &str = "SSH Enabled - version 2.0\nAuthentication methods:publickey,keyboard-interactive,password\nAuthentication Publickey Algorithms:x509v3-ssh-rsa,ssh-rsa\nHostkey Algorithms:x509v3-ssh-rsa,ssh-rsa\nEncryption Algorithms:aes256-ctr,aes192-ctr,aes128-ctr\nMAC Algorithms:hmac-sha1\nKEX Algorithms:diffie-hellman-group-exchange-sha1,diffie-hellman-group14-sha1\nAuthentication timeout: 60 secs; Authentication retries: 3\nMinimum expected Diffie Hellman key size : 2048 bits\nIOS Keys in SECSH format(ssh-rsa, base64 encoded): LAB-SSH-KEY\nModulus Size : 2048 bits\nssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQFIXTUREFIXTUREFIXTUREnewkeynewkeynewkey2\n";

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_documented_reply_is_read_field_by_field() {
        assert!(!verified_against_hardware());
        let s = read(AFTER).unwrap();
        assert_eq!(s.get("enabled"), Some("yes"));
        assert_eq!(s.get("version"), Some("2.0"));
        assert_eq!(
            s.get("encryption algorithms"),
            Some("aes256-ctr,aes192-ctr,aes128-ctr")
        );
        assert_eq!(s.get("mac algorithms"), Some("hmac-sha1"));
        assert_eq!(
            s.get("kex algorithms"),
            Some("diffie-hellman-group-exchange-sha1,diffie-hellman-group14-sha1")
        );
        assert_eq!(s.get("hostkey algorithms"), Some("x509v3-ssh-rsa,ssh-rsa"));
        assert_eq!(
            s.get("authentication methods"),
            Some("publickey,keyboard-interactive,password")
        );
        assert_eq!(s.get("authentication timeout"), Some("60"));
        assert_eq!(s.get("authentication retries"), Some("3"));
        assert_eq!(s.get("dh minimum"), Some("2048"));
        assert_eq!(s.get("key name"), Some("LAB-SSH-KEY"));
        assert_eq!(s.get("modulus"), Some("2048"));
        assert!(s.get("public key").is_some_and(|k| k.contains('…')));
        // An older release's first line, and a reply that is not this one.
        assert_eq!(
            read("SSH Disabled - version 1.99\n%Please create RSA keys to enable SSH (and of atleast 768 bits for SSH v2).\n")
                .unwrap()
                .get("version"),
            Some("1.99")
        );
        assert!(read("% Invalid input detected at '^' marker.\n").is_none());
    }

    #[test]
    fn the_lines_of_a_hardening_are_confirmed_by_the_reply_after_it() {
        let after = read(AFTER).unwrap();
        for l in [
            "ip ssh version 2",
            "ip ssh dh min size 2048",
            "ip ssh rsa keypair-name LAB-SSH-KEY",
            "ip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr",
            "ip ssh server algorithm mac hmac-sha1",
            "ip ssh time-out 60",
        ] {
            assert_eq!(confirms(&after, l), Some(true), "{l}");
        }
        assert_eq!(confirms(&after, "ip ssh dh min size 4096"), Some(false));
        assert_eq!(
            confirms(&after, "ip ssh server algorithm mac hmac-sha2-256"),
            Some(false)
        );
        assert_eq!(confirms(&after, "ip ssh logging events"), None);
        let pushed = lines(&[
            "crypto key generate rsa general-keys label LAB-SSH-KEY modulus 2048",
            "ip ssh rsa keypair-name LAB-SSH-KEY",
            "ip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr",
        ]);
        assert!(expected("key name", Some("LAB-SSH-KEY"), &pushed));
        assert!(expected("modulus", Some("2048"), &pushed));
        assert!(expected("public key", Some("x"), &pushed));
        assert!(expected(
            "encryption algorithms",
            Some("aes256-ctr,aes192-ctr,aes128-ctr"),
            &pushed
        ));
        assert!(!expected(
            "encryption algorithms",
            Some("aes128-ctr"),
            &pushed
        ));
        assert!(!expected("mac algorithms", Some("hmac-sha1"), &pushed));
        assert!(!expected(
            "authentication methods",
            Some("password"),
            &pushed
        ));
        let _ = read(BEFORE).unwrap();
    }
}
