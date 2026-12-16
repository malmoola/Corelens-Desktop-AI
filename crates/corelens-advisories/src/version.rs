//! A software version out of what a device reported.
//!
//! Unlike Diagnose's own reader, a Cisco release keeps its parentheses
//! (`15.2(4)M7`, `9.18(4)22`, `9.3(10)`): the online sources want the
//! version whole.

pub use corelens_diagnose::advisories::compare;

/// Whether a word looks like a version: digits, a dot, a digit.
fn looks_like(w: &str) -> bool {
    let mut it = w.chars();
    let mut digits = 0;
    for c in it.by_ref() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if c == '.' && digits > 0 {
            return it.next().is_some_and(|c| c.is_ascii_digit());
        } else {
            return false;
        }
    }
    false
}

/// A version as given, trimmed of a leading `v` and of what is never part
/// of one; none where it is not one.
pub fn clean(raw: &str) -> Option<String> {
    let mut w = raw
        .trim()
        .trim_start_matches(['(', 'v', 'V'])
        .trim_end_matches([',', ';', ':', '.'])
        .to_string();
    // A trailing `)` is part of `9.3(10)`, but not of `(17.9.4a)`'s end.
    if w.ends_with(')') && w.matches(')').count() > w.matches('(').count() {
        w.pop();
    }
    // Only the characters a version is written in, so nothing else can
    // reach a request.
    let ok = w
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '(' | ')' | '_'));
    (looks_like(&w) && ok && w.len() <= 40).then_some(w)
}

/// The version in a device's own words: the word after `Version`, or else
/// the first word that looks like one. `FL.10.06.0001` → `10.06.0001`.
pub fn from_text(text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    let strip_train = |w: &str| -> String {
        // AOS-CX and AOS-S print a platform prefix: `FL.10.06.0001`, `KB.16.11.0005`.
        match w.split_once('.') {
            Some((p, rest)) if p.len() <= 3 && p.chars().all(|c| c.is_ascii_uppercase()) => {
                rest.to_string()
            }
            _ => w.to_string(),
        }
    };
    for (i, w) in words.iter().enumerate() {
        if w.eq_ignore_ascii_case("version") {
            if let Some(v) = words.get(i + 1).and_then(|n| clean(&strip_train(n))) {
                return Some(v);
            }
        }
    }
    words.iter().find_map(|w| clean(&strip_train(w)))
}

/// Whether a Cisco IOS-family version is IOS XE's numbering (16 and later,
/// no parentheses) rather than classic IOS's.
pub fn is_ios_xe(version: &str) -> bool {
    if version.contains('(') {
        return false;
    }
    version
        .split('.')
        .next()
        .and_then(|m| m.parse::<u32>().ok())
        .is_some_and(|m| (16..100).contains(&m) || m == 3)
}
