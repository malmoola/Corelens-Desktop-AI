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
/// in any of the forms it is written in.
pub fn holds_mark(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    redact::MARKS
        .iter()
        .any(|m| lower.contains(&m.to_ascii_lowercase()))
        || lower.contains("removed-by-corelens")
}

/// Refuses every line that holds a mark: typed, it would set the secret to
/// the mark itself.
pub fn refuse_marks(commands: &[String]) -> Result<(), String> {
    match commands.iter().find(|l| holds_mark(l)) {
        Some(line) => Err(format!(
            "`{}` was refused: it holds {}, the mark Corelens leaves where it took a password, key or community string out of what it shows. Typed, the line would set that secret to the mark itself. Leave the line out, or put {SLOT} where the value goes so the engineer types it in the approval dialog.",
            line.trim(),
            redact::MARK
        )),
        None => Ok(()),
    }
}

/// The text the gate took out of `raw` to make `shown`: what lies between
/// the part they begin with and the part they end with.
fn taken_out<'a>(raw: &'a str, shown: &str) -> &'a str {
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
        &raw[head..end]
    } else {
        raw
    }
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

/// Whether `value` is the device's own stored form of a secret: it stands
/// in the configuration read for the proposal, in an encrypted form, on a
/// line the gate takes a secret out of. A secret the device holds in clear
/// is not taken this way: it would leave its line for another.
fn stored_on_device(value: &str, running: &str, running_shown: &[&str]) -> bool {
    let value = value.trim().trim_matches('"').trim();
    if value.len() < 6 {
        return false;
    }
    running
        .lines()
        .zip(running_shown.iter())
        .any(|(raw, shown)| {
            raw != *shown
                && raw
                    .find(value)
                    .is_some_and(|at| encrypted_form(&raw[..at], value))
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
    let running_masked = redact::as_config(running);
    let running_shown: Vec<&str> = running_masked.lines().collect();
    for (n, (line, shown)) in commands.iter().zip(&shown).enumerate() {
        if slots.contains(&n) {
            let hides = matches!(shown, Ok(s) if !s.contains(SAMPLE));
            if !hides {
                return Err(format!(
                    "`{}` was refused: {SLOT} takes a value typed at approval only on a line Corelens knows sets a password, key or community string, so that the value is never shown or kept. Corelens does not know this line as one: write the value into the line as the platform's configuration writes it, or set it by hand.",
                    line.trim()
                ));
            }
            continue;
        }
        // A line the gate cannot make safe at all is refused where the
        // lines are made ready to be shown, which says so.
        let Ok(shown) = shown else { continue };
        if shown == line {
            continue;
        }
        let value = taken_out(line, shown);
        if !stored_on_device(value, running, &running_shown) {
            return Err(format!(
                "`{}` was refused: it sets a password, key or community string to a value given with the proposal. Whoever proposes a change never sees a secret (Corelens takes them out of everything it shows), so that value was not read from the device and may be made up. Corelens takes such a line only with the device's own stored form of the secret, as its configuration holds it, or with {SLOT} in place of the value, which the engineer then types in the approval dialog. Otherwise leave the line out.",
                gate_shown(line, secrets)
            ));
        }
    }
    Ok(slots)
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
    if holds_mark(value) || value.contains(SLOT) {
        return Some("is a mark Corelens writes, not a value");
    }
    None
}

/// `commands` with each slot filled with the value typed for its line.
pub fn fill(commands: &[String], values: &[(usize, String)]) -> Vec<String> {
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

    const RUNNING: &str = "config vpn ipsec phase1-interface\n    edit \"TU1\"\n        set interface \"port1\"\n        set keylife 28800\n        set psksecret ENC fixtureStoredPskForm0001==\n    next\nend\n";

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
            "edit \"TU1\"",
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
                "edit \"TU1\"",
                line,
                "next",
                "end",
            ]);
            let why = check(&c, RUNNING, &none()).unwrap_err();
            assert!(why.contains("the mark"), "{line}: {why}");
        }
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
            "edit \"TU1\"",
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
            fill(&c, &[(2, "fixture-typed".into())])[2],
            "set description fixture-typed"
        );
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
        ] {
            let c = lines(&[line]);
            assert!(check(&c, "hostname SW1\n", &none()).is_err(), "{line}");
        }
        // The same on a device that holds it already is its own form.
        let running = "username lab privilege 15 secret 5 $1$fixt$fixturefixturefixtur\n";
        let c = lines(&["username lab2 privilege 15 secret 5 $1$fixt$fixturefixturefixtur"]);
        assert_eq!(check(&c, running, &none()), Ok(vec![]));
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
        ] {
            assert!(value_refused(v).is_some(), "{v}");
        }
    }
}
