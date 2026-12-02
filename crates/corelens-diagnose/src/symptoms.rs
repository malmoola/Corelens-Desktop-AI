//! Symptom playbooks: what an engineer hears ("users get no address", "the
//! VPN is down") and the causes worth considering for it, most likely first,
//! each with why. One file per symptom in `resources/diagnose/symptoms/`,
//! versioned, written so field knowledge can be added to them. A run whose
//! complaint matches one favours its causes and says, for each, whether it
//! was found, ruled out, or could not be checked.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hypothesis {
    /// A cause id from `causes.yaml`.
    pub cause: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SymptomPlaybook {
    pub format: u32,
    pub id: String,
    pub version: u32,
    pub title: String,
    /// Words and phrases a complaint about this uses, in lower case.
    pub words: Vec<String>,
    pub hypotheses: Vec<Hypothesis>,
    /// What an engineer who has seen this before would also look at.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// The playbook a complaint is best described by: the one with the most of
/// its words in it, longer phrases counting for more; none when no word is.
pub fn best<'a>(playbooks: &'a [SymptomPlaybook], symptom: &str) -> Option<&'a SymptomPlaybook> {
    let s = symptom.to_lowercase();
    playbooks
        .iter()
        .map(|p| (p, p.words.iter().filter(|w| s.contains(w.as_str())).map(|w| w.split_whitespace().count()).sum::<usize>()))
        .filter(|(_, n)| *n > 0)
        .max_by_key(|(_, n)| *n)
        .map(|(p, _)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pb(id: &str, words: &[&str]) -> SymptomPlaybook {
        SymptomPlaybook { format: 1, id: id.into(), version: 1, title: id.into(), words: words.iter().map(|w| w.to_string()).collect(), hypotheses: Vec::new(), notes: Vec::new() }
    }

    #[test]
    fn the_playbook_with_the_most_of_its_words_wins() {
        let all = vec![pb("dhcp", &["dhcp", "no ip"]), pb("slow", &["slow"]), pb("large", &["large file", "stall"])];
        assert_eq!(best(&all, "Phones get NO IP from DHCP").map(|p| p.id.as_str()), Some("dhcp"));
        assert_eq!(best(&all, "large file transfers stall, the rest is slow").map(|p| p.id.as_str()), Some("large"));
        assert!(best(&all, "the printer is out of paper").is_none());
    }
}
