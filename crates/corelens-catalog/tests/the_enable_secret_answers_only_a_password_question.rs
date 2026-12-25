//! An escalation's secret is typed where the device's last line matches
//! the level's `escalate_prompt` (the session engine reads it case-blind, on any
//! line). That question must be the password's alone: a switch that asks a
//! user name first (an AOS-S manager user, an ICX `aaa authentication
//! enable` to its local users) echoes what is typed there and may log it,
//! so a pattern that also matches `Username:` sends the secret in clear.

use std::path::PathBuf;

use corelens_catalog::load_dir;
use corelens_catalog::schema::Session;
use fancy_regex::Regex;

fn sessions(os: &str, s: &Session, out: &mut Vec<(String, Session)>) {
    out.push((os.to_string(), s.clone()));
    for v in &s.variants {
        sessions(&v.os, &v.session, out);
    }
}

#[test]
fn no_escalation_types_its_secret_at_a_user_name_question() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
    let mut all = Vec::new();
    for c in load_dir(&dir).unwrap() {
        sessions(&c.os, &c.session, &mut all);
    }
    let user_names = [
        "Username:",
        "Username: ",
        "User Name:",
        "User name: ",
        "login:",
        "Login: ",
        "Enter user name:",
    ];
    let mut wrong = Vec::new();
    let mut checked = 0;
    for (os, s) in &all {
        for (name, level) in &s.privilege_levels {
            if !level.escalate_auth {
                continue;
            }
            checked += 1;
            let prompt = level.escalate_prompt.as_deref().unwrap_or("assword");
            let re = Regex::new(&format!("(?mi){prompt}")).unwrap();
            for q in user_names {
                if re.is_match(q).unwrap() {
                    wrong.push(format!("{os} {name}: {prompt:?} matches {q:?}"));
                }
            }
            if !re.is_match("Password:").unwrap() {
                wrong.push(format!(
                    "{os} {name}: {prompt:?} does not match \"Password:\""
                ));
            }
        }
    }
    assert!(checked >= 8, "only {checked} escalations with a secret");
    assert!(
        wrong.is_empty(),
        "escalations that would type the secret at another question: {wrong:#?}"
    );
}

/// The Rust session engine climbs from a level to the one above it by the
/// upper level's `previous`; a level reached by escalation without one
/// cannot be reached at all.
#[test]
fn every_escalated_level_names_the_level_it_is_reached_from() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
    let mut all = Vec::new();
    for c in load_dir(&dir).unwrap() {
        sessions(&c.os, &c.session, &mut all);
    }
    let mut wrong = Vec::new();
    for (os, s) in &all {
        for (name, level) in &s.privilege_levels {
            if level.escalate.is_some()
                && !level
                    .previous
                    .as_ref()
                    .is_some_and(|p| s.privilege_levels.contains_key(p))
            {
                wrong.push(format!("{os} {name}: previous {:?}", level.previous));
            }
        }
    }
    assert!(wrong.is_empty(), "levels with no way into them: {wrong:#?}");
}
