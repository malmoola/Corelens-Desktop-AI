//! A project's document as it is sent when its long strings repeat.
//!
//! A device drawn with a stencil carries the stencil's picture, and a page of
//! such devices carries it once per device: a thousand devices are twenty
//! megabytes of JSON, nearly all of it a dozen pictures repeated. The page
//! sends such a document as text in which each long string is a short mark
//! that gives its number, with the strings beside it, each once
//! (`src/lib/longStrings.ts`). Here the document is made whole again before
//! anything reads or stores it, so what is stored is what it always was.
//!
//! A mark starts with the character U+0001 and `#`, then the string's number.
//! A string of the document's own that starts with U+0001 was written with
//! that character doubled, and is read back as it was.

use serde::Deserialize;
use serde_json::Value;

/// What a mark, and a string written with its first character doubled,
/// starts with.
const MARK: char = '\u{1}';

/// A document as lean text, with its long strings beside it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeanDocument {
    pub text: String,
    pub strings: Vec<String>,
}

impl LeanDocument {
    /// The document whole. An error when the text is not JSON or a mark
    /// names a string that was not sent: nothing is made of such a document,
    /// since what it would be stored as is not what the page holds.
    pub fn whole(&self) -> Result<Value, String> {
        let mut value: Value = serde_json::from_str(&self.text)
            .map_err(|e| format!("The project could not be read as it was sent: {e}"))?;
        fill(&mut value, &self.strings)?;
        Ok(value)
    }
}

/// The document a save stores: the lean one made whole when the page sent
/// one, the package's own otherwise. A save that brings neither is refused,
/// since storing it would put nothing where the project was.
pub fn document_to_store(sent: Value, lean: Option<LeanDocument>) -> Result<Value, String> {
    let document = match lean {
        Some(lean) => lean.whole()?,
        None => sent,
    };
    if document.is_null() {
        return Err("The project arrived without its content, so it was not saved.".into());
    }
    Ok(document)
}

fn fill(value: &mut Value, strings: &[String]) -> Result<(), String> {
    match value {
        Value::String(s) if s.starts_with(MARK) => {
            let rest = &s[MARK.len_utf8()..];
            *s = match rest.strip_prefix('#') {
                Some(number) => number
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| strings.get(n))
                    .ok_or("The project could not be read as it was sent: part of it is missing.")?
                    .clone(),
                None => rest.to_string(),
            };
            Ok(())
        }
        Value::Array(items) => items.iter_mut().try_for_each(|v| fill(v, strings)),
        Value::Object(fields) => fields.values_mut().try_for_each(|v| fill(v, strings)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/ipc")
            .join(format!("{name}.json"));
        serde_json::from_str(
            &std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
        )
        .unwrap()
    }

    /// The page's own lean document, written by its builder, comes back as
    /// the document the page wrote it from.
    #[test]
    fn the_pages_lean_document_is_made_whole() {
        let lean: LeanDocument = serde_json::from_value(fixture("lean_document")).unwrap();
        assert_eq!(lean.whole().unwrap(), fixture("lean_document_whole"));
    }

    #[test]
    fn a_mark_is_its_string_and_a_doubled_first_character_is_one() {
        let lean = LeanDocument {
            text: json!({
                "a": "\u{1}#1",
                "b": ["\u{1}#0", { "c": "\u{1}#1" }],
                "typed": "\u{1}\u{1}#0",
                "also typed": "\u{1}\u{1}",
                "plain": "#1",
                "n": 3,
            })
            .to_string(),
            strings: vec!["first".into(), "second".into()],
        };
        assert_eq!(
            lean.whole().unwrap(),
            json!({
                "a": "second",
                "b": ["first", { "c": "second" }],
                "typed": "\u{1}#0",
                "also typed": "\u{1}",
                "plain": "#1",
                "n": 3,
            })
        );
    }

    #[test]
    fn a_mark_with_no_string_is_refused() {
        for text in [
            r#"{"a":"\u0001#2"}"#,
            r#"{"a":"\u0001#"}"#,
            r#"{"a":"\u0001#-1"}"#,
            r#"{"a":"\u0001#1x"}"#,
            r#"["\u0001#99999999999999999999999"]"#,
        ] {
            let lean = LeanDocument {
                text: text.into(),
                strings: vec!["first".into(), "second".into()],
            };
            assert!(lean.whole().is_err(), "{text}");
        }
    }

    #[test]
    fn a_save_stores_the_lean_document_when_there_is_one_and_never_nothing() {
        let lean = || LeanDocument {
            text: r#"{"pages":[{"picture":"\u0001#0"}]}"#.into(),
            strings: vec!["first".into()],
        };
        let whole = json!({ "pages": [{ "picture": "first" }] });
        assert_eq!(document_to_store(Value::Null, Some(lean())).unwrap(), whole);
        // Sent as it always was.
        let plain = json!({ "pages": [] });
        assert_eq!(document_to_store(plain.clone(), None).unwrap(), plain);
        // Neither: nothing is stored over the project.
        assert!(document_to_store(Value::Null, None).is_err());
        let empty = LeanDocument {
            text: "null".into(),
            strings: Vec::new(),
        };
        assert!(document_to_store(plain, Some(empty)).is_err());
    }

    #[test]
    fn text_that_is_not_json_is_refused() {
        let lean = LeanDocument {
            text: "{".into(),
            strings: Vec::new(),
        };
        assert!(lean.whole().is_err());
    }
}
