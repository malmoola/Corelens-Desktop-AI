//! Lines of a proposal that set a password, a key or a community string.
//!
//! Whoever proposes a change through a tool never sees a secret: every
//! value the gate knows is taken out before anything reaches the tool's
//! caller. A secret in a proposed line is therefore either the mark the
//! gate left (typed back, it would set the secret to the mark), a value
//! made up, or the device's own stored form copied from its
//! configuration. Only the last is taken as proposed. A value the engineer
//! knows is typed by the engineer in the approval dialog: the line names
//! [`SLOT`] where the value goes, the dialog asks for it in a password
//! field, and the line is completed with it only when it is typed into
//! the device. The value is never in the record, the ledger or anything
//! the caller is given back.
//!
//! What counts as a secret is what the gate takes out: the same keywords,
//! for every platform, and the same shapes.

use super::super::redact;

/// Where the value of a secret goes in a proposed line, to be typed by the
/// engineer in the approval dialog.
pub const SLOT: &str = "<secret-typed-at-approval>";

/// A value typed for a slot is no longer than this.
const LONGEST: usize = 128;

/// A sample value put in a slot to ask the gate whether the line is one it
/// takes a secret out of.
const SAMPLE: &str = "SlotSampleValue2468";

/// Whether `line` holds a mark the gate leaves where it took a secret out,
/// or the placeholder it leaves where it held back a personal identifier,
/// in any of the forms they are written in.
pub fn holds_mark(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    redact::MARKS
        .iter()
        .any(|m| lower.contains(&m.to_ascii_lowercase()))
        || lower.contains("removed-by-corelens")
        || holds_placeholder(&lower)
}

/// Whether `line` holds the placeholder of a personal identifier, as
/// written or escaped inside XML.
pub fn holds_placeholder(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains(redact::PERSON) || lower.contains("&lt;person&gt;")
}

/// Refuses every line that holds a mark: typed, it would set the secret to
/// the mark itself, or a name to the placeholder.
pub fn refuse_marks(commands: &[String]) -> Result<(), String> {
    if let Some(line) = commands.iter().find(|l| holds_placeholder(l)) {
        return Err(format!(
            "`{}` was refused: it holds {}, the placeholder Corelens writes where it held back a personal identifier (a user's or a client's name, an e-mail address) from what it shows. Typed, the line would set that name to the placeholder itself. Leave the line out, or have the engineer type it by hand.",
            line.trim(),
            redact::PERSON
        ));
    }
    match commands.iter().find(|l| holds_mark(l)) {
        Some(line) => Err(format!(
            "`{}` was refused: it holds {}, the mark Corelens leaves where it took a password, key or community string out of what it shows. Typed, the line would set that secret to the mark itself. Leave the line out, or put {SLOT} where the value goes so the engineer types it in the approval dialog.",
            line.trim(),
            redact::MARK
        )),
        None => Ok(()),
    }
}

/// Where the text the gate took out of `raw` to make `shown` stands in
/// `raw`: what lies between the part they begin with and the part they end
/// with.
fn taken_out(raw: &str, shown: &str) -> std::ops::Range<usize> {
    let head = raw
        .bytes()
        .zip(shown.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let tail = raw[head..]
        .bytes()
        .rev()
        .zip(shown[head.min(shown.len())..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    // Byte counts over ASCII text (lines are refused otherwise); kept on
    // character boundaries all the same.
    let end = raw.len() - tail;
    if raw.is_char_boundary(head) && raw.is_char_boundary(end) && head <= end {
        head..end
    } else {
        0..raw.len()
    }
}

/// A line as the device reads it: [`redact::as_read`].
fn as_read(line: &str) -> String {
    redact::as_read(line)
}

/// The setting a secret is the value of: the last word before it that is
/// neither a number nor the name of a stored form (`secret 5 …` is
/// `secret`, `set psksecret ENC …` is `psksecret`).
fn setting_of(before: &str) -> String {
    before
        .split_whitespace()
        .rev()
        .map(str::to_ascii_lowercase)
        .find(|w| {
            !w.bytes().all(|b| b.is_ascii_digit())
                && !matches!(
                    w.as_str(),
                    "enc" | "encrypted" | "ciphertext" | "sha512" | "sha256" | "sha1" | "md5"
                )
        })
        .unwrap_or_default()
}

/// Whether `value`, as it stands after `before` on a line, is a secret in
/// a stored form rather than in clear: FortiOS's `ENC …`, a type 5, 7, 8
/// or 9 (IOS, NX-OS, EOS), a crypt or Junos `$n$` hash, AOS-CX's
/// `ciphertext …`.
fn encrypted_form(before: &str, value: &str) -> bool {
    let words: Vec<&str> = value.split_whitespace().collect();
    let (marker, last) = match words.as_slice() {
        [m, v] => (Some(*m), *v),
        [v] => (before.split_whitespace().last(), *v),
        _ => return false,
    };
    let last = last.trim_matches('"');
    let hashed = last.starts_with('$') && last[1..].contains('$');
    hashed
        || matches!(
            marker,
            Some("ENC" | "5" | "7" | "8" | "9" | "ciphertext" | "encrypted" | "sha512")
        )
}

/// Whether `value`, set after `before` on a proposed line, is the device's
/// own stored form of a secret: the whole of a secret the gate takes out
/// of a line of the configuration read for the proposal, in an encrypted
/// form, for the same setting. A secret the device holds in clear is not
/// taken this way: it would leave its line for another.
fn stored_on_device(value: &str, before: &str, running: &str, running_shown: &[&str]) -> bool {
    let bare = |v: &str| v.trim().trim_matches('"').trim().to_string();
    let value = bare(value);
    if value.len() < 6 {
        return false;
    }
    let setting = setting_of(before);
    running
        .lines()
        .zip(running_shown.iter())
        .any(|(raw, shown)| {
            if raw == *shown {
                return false;
            }
            let held = taken_out(raw, shown);
            let (held_before, held) = (&raw[..held.start], &raw[held]);
            bare(held) == value
                && encrypted_form(held_before, held.trim())
                && setting_of(held_before) == setting
        })
}

/// The lines of `commands` that name [`SLOT`], each once at most, and a
/// refusal for any line that sets a secret any other way than to the
/// device's own stored form of it (read in `running`).
pub fn check(
    commands: &[String],
    running: &str,
    secrets: &redact::Secrets,
) -> Result<Vec<usize>, String> {
    refuse_marks(commands)?;
    let mut slots = Vec::new();
    let mut sampled = Vec::with_capacity(commands.len());
    for (n, line) in commands.iter().enumerate() {
        match line.matches(SLOT).count() {
            0 => sampled.push(line.clone()),
            1 => {
                slots.push(n);
                sampled.push(line.replace(SLOT, SAMPLE));
            }
            _ => {
                return Err(format!(
                    "`{}` was refused: it names {SLOT} more than once; a line takes one value typed at approval.",
                    line.trim()
                ))
            }
        }
    }
    let shown = redact::gate_lines(&sampled, secrets);
    // The lines as the device reads them, read as one configuration, so
    // that a keyword shortened or in capitals is known, and a block's
    // context counts (a FortiOS community is the name of its entry).
    let read: Vec<String> = sampled.iter().map(|l| as_read(l)).collect();
    let read_joined = read.join("\n");
    let read_shown = redact::as_config(&read_joined);
    let read_shown: Vec<&str> = read_shown.split('\n').collect();
    let read_shown: Vec<Option<&str>> = if read_shown.len() == read.len() {
        read_shown.into_iter().map(Some).collect()
    } else {
        vec![None; read.len()]
    };
    let running_masked = redact::as_config(running);
    let running_shown: Vec<&str> = running_masked.lines().collect();
    for (n, (line, shown)) in commands.iter().zip(&shown).enumerate() {
        let as_read = &read[n];
        let read_hides = read_shown[n].filter(|s| *s != as_read);
        if slots.contains(&n) {
            let hides = matches!(shown, Ok(s) if !s.contains(SAMPLE))
                || read_hides.is_some_and(|s| !s.contains(SAMPLE));
            if !hides {
                return Err(format!(
                    "`{}` was refused: {SLOT} takes a value typed at approval only on a line Corelens knows sets a password, key or community string, so that the value is never shown or kept. Corelens does not know this line as one: write the value into the line as the platform's configuration writes it, or set it by hand.",
                    line.trim()
                ));
            }
            // Another secret on the line goes out of the shown text with the
            // typed one, and would be sent unseen.
            let beside = match (read_hides, shown) {
                (Some(s), _) => as_read[taken_out(as_read, s)].to_string(),
                (None, Ok(s)) => sampled[n][taken_out(&sampled[n], s)].to_string(),
                _ => String::new(),
            };
            let other = beside
                .split(|c: char| c.is_whitespace() || c == '\u{1}' || "\"';".contains(c))
                .find(|w| !w.is_empty() && !w.contains(SAMPLE) && !says_how(w));
            if let Some(other) = other {
                return Err(format!(
                    "`{}` was refused: besides the value typed at approval it sets another password, key or community string, given with the proposal. A line takes one secret, typed at approval. Set the other by hand.",
                    gate_shown(&line.replace(other, redact::MARK), secrets)
                ));
            }
            continue;
        }
        // A line the gate cannot make safe at all is refused where the
        // lines are made ready to be shown, which says so; one it cannot
        // that sets a secret as the device reads it is held here too.
        let shown = shown.as_ref().ok();
        // The value and what stands before it: as the device reads the
        // line where that is what tells it sets a secret, else as the gate
        // found it (a value the vault holds).
        let (before, value) = match (read_hides, shown) {
            (Some(s), _) => {
                let at = taken_out(as_read, s);
                (
                    as_read[..at.start].replace('\u{1}', " "),
                    as_read[at].replace('\u{1}', " "),
                )
            }
            (None, Some(shown)) if shown != line => {
                let at = taken_out(line, shown);
                (line[..at.start].to_string(), line[at].to_string())
            }
            _ => continue,
        };
        if !stored_on_device(&value, &before, running, &running_shown) {
            let quoted = if value.trim().is_empty() {
                line.clone()
            } else {
                line.replace(value.trim(), redact::MARK)
            };
            return Err(format!(
                "`{}` was refused: it sets a password, key or community string to a value given with the proposal. Whoever proposes a change never sees a secret (Corelens takes them out of everything it shows), so that value was not read from the device and may be made up. Corelens takes such a line only with the device's own stored form of the secret, as its configuration holds it, or with {SLOT} in place of the value, which the engineer then types in the approval dialog. Otherwise leave the line out.",
                gate_shown(&quoted, secrets)
            ));
        }
    }
    Ok(slots)
}

/// Whether a word beside a secret says how it is used or written, and is no
/// secret: a protocol, a key size, a type digit, an access right.
fn says_how(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    word.len() <= 3 && word.chars().all(|c| c.is_ascii_digit())
        || matches!(
            w.as_str(),
            "auth"
                | "priv"
                | "md5"
                | "sha"
                | "sha1"
                | "sha224"
                | "sha256"
                | "sha384"
                | "sha512"
                | "sha-1"
                | "sha-224"
                | "sha-256"
                | "sha-384"
                | "sha-512"
                | "sha-2"
                | "hmac-sha-1"
                | "hmac-sha-256"
                | "hmac-sha-384"
                | "hmac-sha-512"
                | "des"
                | "3des"
                | "aes"
                | "aes-128"
                | "aes-192"
                | "aes-256"
                | "aes128"
                | "aes192"
                | "aes256"
                | "encrypted"
                | "clear"
                | "plaintext"
                | "hex"
                | "ascii"
                | "ro"
                | "rw"
                | "access"
                | "key"
                | "password"
                | "secret"
                | "community"
                | "localizedkey"
                | "enc"
        )
}

/// A line as a refusal may quote it: through the gate.
fn gate_shown(line: &str, secrets: &redact::Secrets) -> String {
    redact::gate(line.trim(), secrets).unwrap_or_else(|_| redact::MARK.to_string())
}

/// Why a value typed for a slot cannot be typed into a device, or nothing.
pub fn value_refused(value: &str) -> Option<&'static str> {
    if value.is_empty() {
        return Some("is empty");
    }
    if value.len() > LONGEST {
        return Some("is longer than 128 characters");
    }
    if !value.chars().all(|c| c.is_ascii_graphic()) {
        return Some("holds a space or a character other than printable ASCII, which a device's line editor does not take as text");
    }
    if value.contains('?') || value.contains('"') {
        return Some(
            "holds `?` or `\"`, which a device's line editor acts on rather than taking as text",
        );
    }
    // FortiOS opens a quote at `'` that takes in the lines after it, and
    // drops a `\` as the start of an escape; neither is typed anywhere.
    if value.contains('\'') || value.contains('\\') {
        return Some(
            "holds `'` or `\\`, which some devices' line editors act on rather than taking as text (FortiOS opens a quote at `'` and drops a `\\`)",
        );
    }
    if holds_mark(value) || value.contains(SLOT) {
        return Some("is a mark Corelens writes, not a value");
    }
    None
}

/// `commands` with each slot filled with the value typed for its line.
pub fn fill(commands: &[String], values: &[(usize, &str)]) -> Vec<String> {
    commands
        .iter()
        .enumerate()
        .map(|(n, line)| match values.iter().find(|(at, _)| *at == n) {
            Some((_, v)) => line.replace(SLOT, v),
            None => line.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNNING: &str = "config vpn ipsec phase1-interface\n    edit \"vpn-to-branch\"\n        set interface \"port1\"\n        set keylife 28800\n        set psksecret ENC fixtureStoredPskForm0001==\n    next\nend\n";

    fn lines(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    fn none() -> redact::Secrets {
        redact::Secrets::new(Vec::new())
    }

    #[test]
    fn a_made_up_pre_shared_key_is_refused() {
        let c = lines(&[
            "config vpn ipsec phase1-interface",
            "edit \"vpn-to-branch\"",
            "set keylife 3600",
            "set psksecret fixture-made-up-key",
            "next",
            "end",
        ]);
        let why = check(&c, RUNNING, &none()).unwrap_err();
        assert!(why.contains("may be made up"), "{why}");
        assert!(!why.contains("fixture-made-up-key"), "{why}");
    }

    #[test]
    fn the_mark_is_refused_wherever_it_stands() {
        for line in [
            "set psksecret <removed-by-corelens>",
            "set psksecret ENC <removed-by-corelens>",
            "snmp-server community <REMOVED-BY-CORELENS> RO",
            "set description \"&lt;removed-by-corelens&gt;\"",
            "set psksecret <redacted>",
        ] {
            let c = lines(&[
                "config vpn ipsec phase1-interface",
                "edit \"vpn-to-branch\"",
                line,
                "next",
                "end",
            ]);
            let why = check(&c, RUNNING, &none()).unwrap_err();
            assert!(why.contains("the mark"), "{line}: {why}");
        }
    }

    /// A personal identifier held back is shown as a placeholder; typed,
    /// it would set a name or a user to the placeholder itself.
    #[test]
    fn the_personal_placeholder_is_refused_wherever_it_stands() {
        for line in [
            "username <person>#3fa9c1 privilege 1 secret 5 $1$fixt$fixturefixturefixtur",
            "set description \"<PERSON>#3fa9c1\"",
            "set description \"&lt;person&gt;#3fa9c1\"",
        ] {
            let c = lines(&[line]);
            let why = check(&c, RUNNING, &none()).unwrap_err();
            assert!(why.contains("placeholder"), "{line}: {why}");
        }
        assert!(value_refused("<person>#3fa9c1").is_some());
    }

    #[test]
    fn the_devices_own_stored_form_is_taken() {
        let c = lines(&[
            "config vpn ipsec phase1-interface",
            "edit \"TU2\"",
            "set psksecret ENC fixtureStoredPskForm0001==",
            "next",
            "end",
        ]);
        assert_eq!(check(&c, RUNNING, &none()), Ok(vec![]));
    }

    #[test]
    fn a_value_typed_at_approval_is_taken_only_on_a_secret_line() {
        let c = lines(&[
            "config vpn ipsec phase1-interface",
            "edit \"vpn-to-branch\"",
            &format!("set psksecret {SLOT}"),
            "next",
            "end",
        ]);
        assert_eq!(check(&c, RUNNING, &none()), Ok(vec![2]));
        let c = lines(&[
            "config system interface",
            "edit \"port5\"",
            &format!("set description {SLOT}"),
            "next",
            "end",
        ]);
        assert!(check(&c, RUNNING, &none())
            .unwrap_err()
            .contains("does not know this line"));
        let twice = lines(&[&format!("set psksecret {SLOT} {SLOT}")]);
        assert!(check(&twice, RUNNING, &none())
            .unwrap_err()
            .contains("more than once"));
        assert_eq!(
            fill(&c, &[(2, "fixture-typed")])[2],
            "set description fixture-typed"
        );
    }

    /// A second secret beside the typed one leaves the shown line with it.
    #[test]
    fn a_line_with_a_typed_value_sets_no_other_secret() {
        let both = lines(&[&format!(
            "snmp-server user U G v3 auth sha EXAMPLE-KNOWN priv aes 128 {SLOT}"
        )]);
        let why = check(&both, "", &none()).unwrap_err();
        assert!(
            why.contains("besides the value typed") && !why.contains("EXAMPLE-KNOWN"),
            "{why}"
        );
        for one in [
            format!("snmp-server user U G v3 auth sha {SLOT}"),
            format!("snmp-server community {SLOT} RO"),
            format!("username ops secret 0 {SLOT}"),
            format!("set psksecret {SLOT}"),
        ] {
            assert_eq!(
                check(&lines(&[&one]), "", &none()).unwrap(),
                vec![0],
                "{one}"
            );
        }
    }

    #[test]
    fn secrets_of_every_platform_the_gate_knows_are_held_to_it() {
        for line in [
            "enable secret 9 $9$fixtureMADEUPfixtureMADEUP",
            "username lab privilege 15 secret 5 $1$fixt$fixturefixturefixtur",
            "snmp-server community fixture-community RO",
            "tacacs-server host 192.0.2.9 key 7 0822455D0A16",
            "set system root-authentication encrypted-password \"$6$fixture$fixturefixture\"",
            "set password fixture-made-up",
            "set passwd fixture-made-up",
            "set secret fixture-made-up",
            "set key fixture-made-up",
            // `authentication` shortens `authentication-key` here, and a
            // user may be called `authentication`.
            "ntp authentication 1 md5 MadeUpKeyZZ",
            "username authentication sec 0 MadeUpKeyZZ",
        ] {
            let c = lines(&[line]);
            assert!(check(&c, "hostname SW1\n", &none()).is_err(), "{line}");
        }
        // A mode set with `authentication` alone holds no secret.
        for line in [
            "ip ospf authentication",
            "ip ospf authentication message-digest",
            "ip ospf authentication null",
            "ip ospf authentication key-chain KC",
            "authentication port-control auto",
            "authentication host-mode multi-auth",
        ] {
            let c = lines(&["interface GigabitEthernet1/0/1", line]);
            assert_eq!(check(&c, "hostname SW1\n", &none()), Ok(vec![]), "{line}");
        }
        // The same on a device that holds it already is its own form.
        let running = "username lab privilege 15 secret 5 $1$fixt$fixturefixturefixtur\n";
        let c = lines(&["username lab2 privilege 15 secret 5 $1$fixt$fixturefixturefixtur"]);
        assert_eq!(check(&c, running, &none()), Ok(vec![]));
    }

    #[test]
    fn a_secret_line_however_it_is_spelled_is_held_to_it() {
        for c in [
            lines(&["SNMP-SERVER COMMUNITY fixture-made-up RO"]),
            lines(&["snmp-s comm fixture-made-up RO"]),
            lines(&["enable sec 0 fixture-made-up"]),
            lines(&["username bob pass 0 fixture-made-up"]),
            lines(&["Username bob priv 15 Secret 0 fixture-made-up"]),
            lines(&["set protocols bgp group G authentication-key \"made up key\""]),
            lines(&[
                "config system snmp community",
                "edit 1",
                "set name fixture-made-up",
                "next",
                "end",
            ]),
        ] {
            let why = check(&c, RUNNING, &none()).unwrap_err();
            assert!(why.contains("may be made up"), "{c:?}: {why}");
            assert!(
                !why.contains("fixture-made-up") && !why.contains("made up key"),
                "{why}"
            );
        }
        // The slot is taken on the same lines.
        let c = lines(&[&format!("snmp-s comm {SLOT} RO")]);
        assert_eq!(check(&c, RUNNING, &none()), Ok(vec![0]));
        let c = lines(&[
            "config system snmp community",
            "edit 1",
            &format!("set name {SLOT}"),
            "next",
            "end",
        ]);
        assert_eq!(check(&c, RUNNING, &none()), Ok(vec![2]));
        // A name elsewhere is a name.
        let c = lines(&[
            "config system interface",
            "edit \"port1\"",
            "set name x",
            "next",
            "end",
        ]);
        assert_eq!(check(&c, RUNNING, &none()), Ok(vec![]));
    }

    #[test]
    fn only_the_whole_stored_form_on_its_own_setting_is_taken() {
        for line in [
            "set psksecret ENC fixtureStor",
            "set psksecret ENC fixtureStoredPskForm0001",
            "set psksecret ENC xfixtureStoredPskForm0001==",
        ] {
            let c = lines(&[
                "config vpn ipsec phase1-interface",
                "edit \"TU2\"",
                line,
                "next",
                "end",
            ]);
            assert!(check(&c, RUNNING, &none()).is_err(), "{line}");
        }
        // The stored form of one setting is not another setting's.
        let running = "config system admin\n    edit \"a\"\n        set password ENC fixtureStoredPwForm000001\n    next\nend\n";
        let c = lines(&[
            "config vpn ipsec phase1-interface",
            "edit \"TU2\"",
            "set psksecret ENC fixtureStoredPwForm000001",
            "next",
            "end",
        ]);
        assert!(check(&c, running, &none()).is_err());
        let running = "username lab privilege 15 secret 5 $1$fixt$fixturefixturefixtur\n";
        let c = lines(&["username lab2 privilege 15 secret 5 $1$fixt$fixturefix"]);
        assert!(check(&c, running, &none()).is_err());
    }

    #[test]
    fn an_ordinary_line_is_untouched() {
        let c = lines(&[
            "config system interface",
            "edit \"port5\"",
            "set description \"spare\"",
            "next",
            "end",
        ]);
        assert_eq!(check(&c, RUNNING, &none()), Ok(vec![]));
    }

    #[test]
    fn the_tool_tells_its_caller_where_a_secret_goes() {
        let d = corelens_mcp::tools::find("propose_config_change")
            .unwrap()
            .description;
        assert!(d.contains(SLOT) && d.contains(redact::MARK), "{d}");
    }

    #[test]
    fn a_typed_value_is_held_to_what_a_line_editor_takes() {
        assert!(value_refused("fixture-Typed-1").is_none());
        for v in [
            "",
            "two words",
            "a?b",
            "a\"b",
            "<removed-by-corelens>",
            &"x".repeat(129),
            "fixture'quote",
            "fixture\\slash",
        ] {
            assert!(value_refused(v).is_some(), "{v}");
        }
    }
}
