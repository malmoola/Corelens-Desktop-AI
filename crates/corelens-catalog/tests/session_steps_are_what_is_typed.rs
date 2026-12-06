//! Each catalog's session steps are the characters a session types, not the
//! source text of the driver they were read from: a step scrapli writes as
//! `"screen-width 256\ny\n\n"` holds three line ends, not backslashes.

use std::path::PathBuf;

use corelens_catalog::load_dir;
use corelens_catalog::schema::Session;

fn steps(s: &Session) -> Vec<String> {
    let mut out = s.on_open.clone();
    let strings = |v: Option<&serde_yaml_ng::Value>| -> Vec<String> {
        v.and_then(|v| v.as_sequence())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    out.extend(strings(s.rest.get("on_close")));
    out.extend(strings(s.rest.get("paging").and_then(|p| p.get("off"))));
    for v in &s.variants {
        out.extend(steps(&v.session));
    }
    out
}

#[test]
fn no_session_step_holds_an_escape_where_a_line_end_is_meant() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
    let mut found = Vec::new();
    for c in load_dir(&dir).unwrap() {
        let s = &c.session;
        for step in steps(s) {
            if step.contains('\\') {
                found.push(format!("{}: {step:?}", c.os));
            }
        }
    }
    assert!(
        found.is_empty(),
        "steps typed with their source's escapes: {found:#?}"
    );
}

#[test]
fn vrp_opens_by_answering_the_width_question_with_line_ends() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
    let vrp = load_dir(&dir)
        .unwrap()
        .into_iter()
        .find(|c| c.os == "huawei_vrp")
        .unwrap();
    assert_eq!(
        vrp.session.on_open,
        ["screen-length 0 temporary", "screen-width 256\ny\n\n"]
    );
}
