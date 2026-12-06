//! AOS-S's prompt as both session engines find it: the catalog's
//! `prompt_pattern` searched case-blind per line, and its privilege levels
//! read off the text that matched. ProCurve allows a quoted system name
//! with spaces (`hostname "Core Switch 1"` draws `Core Switch 1#`), and
//! draws its prompt with cursor codes that, taken out, can leave it on the
//! same line as what came before.

use std::path::PathBuf;

use corelens_catalog::load_dir;
use fancy_regex::Regex;

#[test]
fn an_aos_s_prompt_is_found_with_spaces_in_its_name_and_after_text_on_its_line() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
    let aoss = load_dir(&dir)
        .unwrap()
        .into_iter()
        .find(|c| c.os == "aoss")
        .unwrap();
    let prompt = Regex::new(&format!(
        "(?mi){}",
        aoss.session.prompt_pattern.as_deref().unwrap()
    ))
    .unwrap();
    let level = |text: &str| -> Vec<String> {
        aoss.session
            .privilege_levels
            .iter()
            .filter(|(_, l)| {
                Regex::new(&format!("(?mi){}", l.pattern))
                    .unwrap()
                    .is_match(text)
                    .unwrap()
            })
            .map(|(n, _)| n.clone())
            .collect()
    };
    for (buffer, want) in [
        ("\nSW-ACC-1# ", "privilege_exec"),
        ("\nSW-ACC-1> ", "exec"),
        ("\nSW-ACC-1(config)# ", "privilege_exec"),
        ("\nCore Switch 1# ", "privilege_exec"),
        ("\nCore Switch 1> ", "exec"),
        ("Press any key to continue\nSW-ACC-1# ", "privilege_exec"),
        // The cursor codes before the prompt taken out with no line end.
        (
            "Status and Counters - General System InformationSW-ACC-1# ",
            "privilege_exec",
        ),
    ] {
        let found = prompt
            .find(buffer)
            .unwrap()
            .unwrap_or_else(|| panic!("no prompt in {buffer:?}"));
        let text = found.as_str().trim();
        assert_eq!(level(text), [want], "{buffer:?}: the prompt {text:?}");
    }
    for line in [
        "  1/1/1   Up    1000FDx",
        "Status and Counters - General System Information",
        "#######################",
        "  System Name        : SW-ACC-1",
        ";J9850A Configuration Editor; Created on release #KB.16.10.0010",
        "#",
        ">",
    ] {
        assert!(
            !prompt.is_match(&format!("{line}\n")).unwrap(),
            "{line:?} is taken for the prompt"
        );
    }
}
