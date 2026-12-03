//! Symptom playbooks: what an engineer hears ("users get no address", "the
//! VPN is down") and the causes worth considering for it, most likely first,
//! each with why. One file per symptom in `resources/diagnose/symptoms/`,
//! versioned, written so field knowledge can be added to them. A run whose
//! complaint matches one favours its causes and says, for each, whether it
//! was found, ruled out, or could not be checked.
//!
//! A complaint is matched by what it says rather than by its exact words.
//! The complaint and every playbook's words are read the same way, by the
//! rules in `resources/diagnose/vocabulary.yaml`: device names left out,
//! split into clauses, each word cut to its stem, and the other ways of
//! saying a thing replaced by one word. A playbook's word is found when all
//! of its words stand close together in one clause of the complaint, within
//! twice its own length. Each
//! word of the complaint found that way counts for more the fewer playbooks
//! use it, so a word every playbook has decides nothing; a word that says
//! what still works counts double, since it is what narrows a problem down;
//! a clause that only adds to another ("too", "so ...") counts for half. The
//! playbook with the most wins, and none is chosen below [`CONFIDENT`].

use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    /// Its words say when a problem began rather than what fails: it is
    /// chosen only when no other playbook is.
    #[serde(default)]
    pub context: bool,
    /// Words and phrases a complaint about this uses, in lower case and in
    /// their plainest form: the vocabulary supplies the other ways of saying
    /// them.
    pub words: Vec<String>,
    pub hypotheses: Vec<Hypothesis>,
    /// What an engineer who has seen this before would also look at.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// How a complaint is read: `resources/diagnose/vocabulary.yaml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vocabulary {
    pub format: u32,
    /// Words a `not` straight before belongs to.
    pub actions: Vec<String>,
    /// Forms that mark a clause as adding to another.
    pub secondary: Vec<String>,
    /// Words that start a new clause.
    pub clause_breaks: Vec<String>,
    /// Words never cut to a stem.
    pub exact: Vec<String>,
    /// Words dropped once the forms are read.
    pub ignore: Vec<String>,
    /// Each word, and the forms read as it.
    pub same: BTreeMap<String, Vec<String>>,
}

/// The lowest score a complaint's best playbook needs to be chosen: about
/// one word that a single playbook uses, or two that a few share.
pub const CONFIDENT: f64 = 2.5;

/// Something fails, is missing or is absent.
const NOT: &str = "not";
/// Something works.
const OK: &str = "ok";
/// Nobody is affected.
const UNAFFECTED: &str = "unaffected";
/// The reader's own mark for a clause that adds to another; never a word.
const ALSO: &str = "\u{1}also";
/// What a playbook word that says something works counts for.
const WORKS_WEIGHT: f64 = 2.0;
/// What a clause that adds to another counts for.
const SECONDARY_WEIGHT: f64 = 0.5;

/// One clause of a complaint, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Clause {
    pub words: Vec<String>,
    /// It adds to another clause ("the VPN is down too").
    pub secondary: bool,
}

impl Clause {
    /// It says what still works or that nobody is affected.
    fn says_works(&self) -> bool {
        self.words.iter().any(|w| w == OK || w == UNAFFECTED) && !self.words.iter().any(|w| w == NOT)
    }
}

/// A playbook as the matcher holds it.
#[derive(Debug)]
struct Book {
    id: String,
    context: bool,
    terms: Vec<Term>,
}

/// One of a playbook's words, read.
#[derive(Debug)]
struct Term {
    said: String,
    words: Vec<String>,
}

/// A playbook's score for a complaint.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    pub playbook: String,
    pub score: f64,
    /// The playbook's words found in the complaint, as the playbook has them.
    pub found: Vec<String>,
}

/// The complaint reader and every symptom playbook, read once.
#[derive(Debug)]
pub struct Matcher {
    forms: HashMap<Vec<String>, Vec<String>>,
    longest: usize,
    exact: BTreeSet<String>,
    ignore: BTreeSet<String>,
    breaks: BTreeSet<String>,
    actions: BTreeSet<String>,
    books: Vec<Book>,
    weight: HashMap<String, f64>,
}

impl Matcher {
    /// Reads the vocabulary and every playbook's words; the first problem
    /// names the file and the word.
    pub fn new(vocabulary: &Vocabulary, playbooks: &[SymptomPlaybook]) -> Result<Matcher, String> {
        if vocabulary.format != 1 {
            return Err(format!("vocabulary.yaml: format {} is not one this build reads", vocabulary.format));
        }
        for w in [NOT, OK, UNAFFECTED] {
            if !vocabulary.same.contains_key(w) {
                return Err(format!("vocabulary.yaml: `same` has no `{w}`, which the matcher needs"));
            }
        }
        let mut m = Matcher {
            forms: HashMap::new(),
            longest: 1,
            exact: vocabulary.exact.iter().cloned().collect(),
            ignore: BTreeSet::new(),
            breaks: vocabulary.clause_breaks.iter().cloned().collect(),
            actions: BTreeSet::new(),
            books: Vec::new(),
            weight: HashMap::new(),
        };
        m.ignore = vocabulary.ignore.iter().map(|w| m.stem(w)).collect();
        let add = |m: &mut Matcher, form: &str, to: &[String]| -> Result<(), String> {
            let key: Vec<String> = tokens(&form.to_lowercase()).iter().map(|t| m.stem(t)).collect();
            if key.is_empty() {
                return Err(format!("vocabulary.yaml: \"{form}\" has no word in it"));
            }
            if let Some(was) = m.forms.get(&key) {
                if was != to {
                    return Err(format!("vocabulary.yaml: \"{form}\" is read both as \"{}\" and as \"{}\"", was.join(" "), to.join(" ")));
                }
            }
            m.longest = m.longest.max(key.len());
            m.forms.insert(key, to.to_vec());
            Ok(())
        };
        for (word, forms) in &vocabulary.same {
            let to: Vec<String> = word.split_whitespace().map(str::to_string).collect();
            if let Some(w) = to.iter().find(|w| m.ignore.contains(*w)) {
                return Err(format!("vocabulary.yaml: \"{word}\" would be read and then ignored, since `ignore` has \"{w}\""));
            }
            if to.len() == 1 {
                add(&mut m, word, &to)?;
            }
            for f in forms {
                add(&mut m, f, &to)?;
            }
        }
        for f in &vocabulary.secondary {
            add(&mut m, f, &[ALSO.to_string()])?;
        }
        for a in &vocabulary.actions {
            match m.read(a).as_slice() {
                [c] if c.words.len() == 1 => {
                    m.actions.insert(c.words[0].clone());
                }
                _ => return Err(format!("vocabulary.yaml: the action \"{a}\" is not read as one word")),
            }
        }
        for p in playbooks {
            let mut terms = Vec::new();
            for said in &p.words {
                let words = match m.read(said).as_slice() {
                    [c] if !c.secondary => {
                        let mut seen = BTreeSet::new();
                        c.words.iter().filter(|w| seen.insert(w.to_string())).cloned().collect::<Vec<String>>()
                    }
                    [] => return Err(format!("symptoms/{}.yaml: \"{said}\" has no word the reader keeps", p.id)),
                    _ => return Err(format!("symptoms/{}.yaml: \"{said}\" is read as more than one clause, or as one that adds to another", p.id)),
                };
                if words.iter().all(|w| w == NOT || w == OK) {
                    return Err(format!("symptoms/{}.yaml: \"{said}\" says only that something fails or works, not what", p.id));
                }
                terms.push(Term { said: said.clone(), words });
            }
            m.books.push(Book { id: p.id.clone(), context: p.context, terms });
        }
        let mut used: HashMap<String, usize> = HashMap::new();
        for b in &m.books {
            let words: BTreeSet<&String> = b.terms.iter().flat_map(|t| &t.words).collect();
            for w in words {
                *used.entry(w.clone()).or_default() += 1;
            }
        }
        let n = m.books.len() as f64;
        m.weight = used.into_iter().map(|(w, df)| (w, (1.0 + n / df as f64).ln())).collect();
        Ok(m)
    }

    /// The stem of one lower-case word: a plural's s, an -ing or -ed and a
    /// final e cut, a doubled consonant left single (dropped, dropping: drop).
    fn stem(&self, word: &str) -> String {
        if word.len() <= 3 || self.exact.contains(word) {
            return word.to_string();
        }
        let mut s = word.to_string();
        if s.ends_with("ies") && s.len() > 4 {
            s.truncate(s.len() - 3);
            s.push('y');
        } else if s.ends_with("sses") {
            s.truncate(s.len() - 2);
        } else if s.ends_with('s') && !s.ends_with("ss") && !s.ends_with("us") && !s.ends_with("is") {
            s.truncate(s.len() - 1);
        }
        let undouble = |mut x: String| {
            let b = x.as_bytes();
            if b.len() >= 2 && b[b.len() - 1] == b[b.len() - 2] && !b"lsz".contains(&b[b.len() - 1]) {
                x.pop();
            }
            x
        };
        if s.ends_with("ing") && s.len() >= 6 {
            s.truncate(s.len() - 3);
            s = undouble(s);
        } else if s.ends_with("ed") && s.len() >= 5 {
            s.truncate(s.len() - 2);
            s = undouble(s);
        }
        if s.ends_with('e') && s.len() > 3 {
            s.pop();
        }
        s
    }

    /// A complaint, read into clauses of words.
    pub fn read(&self, text: &str) -> Vec<Clause> {
        let text = without_names(text).to_lowercase().replace('\u{2019}', "'");
        let mut raw: Vec<Vec<String>> = Vec::new();
        for part in clauses(&text) {
            let mut cur = Vec::new();
            for t in tokens(part) {
                if self.breaks.contains(&t) {
                    raw.push(std::mem::take(&mut cur));
                } else {
                    cur.push(self.stem(&t));
                }
            }
            raw.push(cur);
        }
        let mut out = Vec::new();
        for c in raw {
            let mut words: Vec<String> = Vec::new();
            let mut i = 0;
            while i < c.len() {
                let mut n = self.longest.min(c.len() - i);
                loop {
                    if n == 0 {
                        words.push(c[i].clone());
                        i += 1;
                        break;
                    }
                    if let Some(to) = self.forms.get(&c[i..i + n]) {
                        words.extend(to.iter().cloned());
                        i += n;
                        break;
                    }
                    n -= 1;
                }
            }
            let secondary = words.iter().any(|w| w == ALSO);
            words.retain(|w| w != ALSO && !self.ignore.contains(w));
            if !words.is_empty() {
                out.push(Clause { words, secondary });
            }
        }
        out
    }

    /// Where one playbook word is found in one clause: the positions of its
    /// words, closest together, or none.
    fn find(&self, term: &Term, clause: &Clause) -> Option<Vec<usize>> {
        let c = &clause.words;
        let mut options: Vec<Vec<usize>> = Vec::new();
        for w in &term.words {
            let at: Vec<usize> = (0..c.len())
                .filter(|&i| &c[i] == w)
                // A `not` that belongs to the action after it is read only
                // by a word that has that action.
                .filter(|&i| w != NOT || !c.get(i + 1).is_some_and(|next| self.actions.contains(next) && !term.words.contains(next)))
                .collect();
            if at.is_empty() {
                return None;
            }
            options.push(at);
        }
        // Every way of picking one position per word, the last word's
        // positions turning fastest; the first with the smallest span wins.
        // Close together: within twice the word's own length.
        let allowed = 2 * term.words.len();
        let span = |at: &[usize]| at.iter().max().unwrap_or(&0) - at.iter().min().unwrap_or(&0) + 1;
        let mut pick = vec![0usize; options.len()];
        let mut best: Option<Vec<usize>> = None;
        'every: loop {
            let at: Vec<usize> = pick.iter().zip(&options).map(|(&k, o)| o[k]).collect();
            if span(&at) <= allowed && best.as_ref().is_none_or(|b| span(&at) < span(b)) {
                best = Some(at);
            }
            for k in (0..pick.len()).rev() {
                pick[k] += 1;
                if pick[k] < options[k].len() {
                    continue 'every;
                }
                pick[k] = 0;
            }
            break;
        }
        let at = best?;
        let (lo, hi) = (*at.iter().min()?, *at.iter().max()?);
        // A word without `not` is not read across one.
        if !term.words.iter().any(|w| w == NOT) && c[lo..=hi].iter().any(|w| w == NOT) {
            return None;
        }
        Some(at)
    }

    /// Every playbook the complaint says anything of, best first. A playbook
    /// whose words say only when a problem began is left out when another
    /// is confident.
    pub fn rank(&self, complaint: &str) -> Vec<Ranked> {
        let clauses = self.read(complaint);
        let has_primary = clauses.iter().any(|c| !c.secondary);
        let mut out: Vec<(Ranked, bool)> = Vec::new();
        for book in &self.books {
            let mut covered: BTreeMap<(usize, usize), f64> = BTreeMap::new();
            let mut found = Vec::new();
            for term in &book.terms {
                let says_works = term.words.iter().any(|w| w == OK || w == UNAFFECTED);
                let factor = if term.words.iter().any(|w| w == OK) { WORKS_WEIGHT } else { 1.0 };
                for (ci, clause) in clauses.iter().enumerate() {
                    if clause.says_works() && !says_works {
                        continue;
                    }
                    if let Some(at) = self.find(term, clause) {
                        for i in at {
                            let f = covered.entry((ci, i)).or_insert(0.0);
                            *f = f.max(factor);
                        }
                        found.push(term.said.clone());
                        break;
                    }
                }
            }
            let score: f64 = covered
                .iter()
                .map(|(&(ci, i), &f)| {
                    let clause = &clauses[ci];
                    let w = self.weight.get(&clause.words[i]).copied().unwrap_or(0.0);
                    w * f * if clause.secondary && has_primary { SECONDARY_WEIGHT } else { 1.0 }
                })
                .sum();
            if score > 0.0 {
                out.push((Ranked { playbook: book.id.clone(), score, found }, book.context));
            }
        }
        if out.iter().any(|(r, context)| !context && r.score >= CONFIDENT) {
            out.retain(|(_, context)| !context);
        }
        out.sort_by(|(a, _), (b, _)| b.score.total_cmp(&a.score).then_with(|| a.playbook.cmp(&b.playbook)));
        out.into_iter().map(|(r, _)| r).collect()
    }

    /// The playbook a complaint is best described by, when one is confident.
    pub fn best(&self, complaint: &str) -> Option<Ranked> {
        self.rank(complaint).into_iter().next().filter(|r| r.score >= CONFIDENT)
    }
}

/// A word that is a device's name: a hyphen and a digit (CORE-2, acc-j1),
/// or capitals followed by digits (SW1).
fn is_name(word: &str) -> bool {
    let hyphenated = word.contains('-') && word.split('-').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    if hyphenated && word.bytes().any(|b| b.is_ascii_digit()) {
        return true;
    }
    let b = word.as_bytes();
    let caps = b.iter().take_while(|c| c.is_ascii_uppercase()).count();
    caps >= 2 && caps < b.len() && b[caps].is_ascii_digit() && b[caps..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The text with every device name left out, its punctuation kept.
fn without_names(text: &str) -> String {
    text.split_whitespace()
        .map(|raw| {
            let (Some(start), Some(last)) = (raw.find(|c: char| c.is_ascii_alphanumeric()), raw.rfind(|c: char| c.is_ascii_alphanumeric())) else {
                return raw.to_string();
            };
            let core = &raw[start..=last];
            let core = core.strip_suffix("'s").or_else(|| core.strip_suffix("\u{2019}s")).unwrap_or(core);
            if is_name(core) {
                format!("{}{}", &raw[..start], &raw[last + 1..])
            } else {
                raw.to_string()
            }
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// The text split where a clause ends: at ; ! ? ( ), and at . , : before a
/// space or the end (so 802.1X and 10.30.0.25 stay whole).
fn clauses(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let ends = match c {
            ';' | '!' | '?' | '(' | ')' => true,
            '.' | ',' | ':' => chars.peek().is_none_or(|(_, n)| n.is_whitespace()),
            _ => false,
        };
        if ends {
            out.push(&text[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&text[start..]);
    out
}

/// The words of lower-case text: letters, digits and apostrophes, with a
/// possessive 's left off.
fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '\''))
        .map(|t| t.trim_matches('\''))
        .map(|t| if t.len() > 2 { t.strip_suffix("'s").unwrap_or(t) } else { t })
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher() -> &'static Matcher {
        &crate::Library::embedded().symptom_matcher
    }

    fn words(text: &str) -> Vec<Vec<String>> {
        matcher().read(text).into_iter().map(|c| c.words).collect()
    }

    fn best(text: &str) -> Option<String> {
        matcher().best(text).map(|r| r.playbook)
    }

    fn score(text: &str, playbook: &str) -> f64 {
        matcher().rank(text).into_iter().find(|r| r.playbook == playbook).map(|r| r.score).unwrap_or(0.0)
    }

    #[test]
    fn a_device_s_name_is_not_read_as_words() {
        assert_eq!(words("LEAF-1's power supplies"), words("its power supplies"));
        assert_eq!(words("SSH to CORE-2 fails"), words("SSH fails"));
        assert_eq!(words("SW1 rebooted"), words("rebooted"));
        // 802.1X and an address are not names, and stay whole.
        assert_eq!(words("802.1X fails").len(), 1);
        assert!(words("the printer at 10.30.0.25 drops").concat().contains(&"25".to_string()));
    }

    #[test]
    fn the_ways_of_saying_a_thing_read_the_same() {
        assert_eq!(words("drops"), words("dropping"));
        assert_eq!(words("it dropped"), words("it disconnects"));
        assert_eq!(words("can't reach the server"), words("unable to get to the servers"));
        assert_eq!(words("the server is unreachable"), words("the server can't be reached"));
        assert_eq!(words("Wi-Fi"), words("wireless"));
        // A word listed whole is not cut to a stem that another word shares.
        assert_ne!(words("monitoring"), words("monitor"));
    }

    #[test]
    fn a_complaint_is_split_into_clauses() {
        let read = matcher().read("The web page works, but the client can't connect; the VPN is down too.");
        assert_eq!(read.len(), 3, "{read:?}");
        assert!(read[0].says_works() && !read[1].says_works(), "{read:?}");
        assert!(!read[1].secondary && read[2].secondary, "{read:?}");
    }

    #[test]
    fn what_still_works_is_not_the_complaint_and_narrows_it_down() {
        assert_eq!(score("the internet still works", "internet-down"), 0.0);
        assert_eq!(best("The branch's IPsec VPN went down an hour ago; the internet still works.").as_deref(), Some("site-vpn-down"));
        assert_eq!(best("Ping works but the application won't load.").as_deref(), Some("ping-works-tcp-fails"));
    }

    #[test]
    fn a_word_is_not_read_across_a_not() {
        assert!(score("the VPN dropped and comes back", "intermittent-drops") > score("the VPN dropped and hasn't come back", "intermittent-drops"));
    }

    #[test]
    fn a_not_before_an_action_belongs_to_the_action() {
        assert_eq!(best("Devices on the guest VLAN are not being handed an address.").as_deref(), Some("no-ip-address"));
        assert!(score("the guest VLAN is down", "one-vlan-down") > score("the guest VLAN can't connect to the server", "one-vlan-down"));
    }

    #[test]
    fn a_change_is_the_complaint_only_when_nothing_else_is() {
        assert_eq!(best("Everything broke after last night's maintenance window.").as_deref(), Some("after-a-change"));
        assert_eq!(best("Since last night's change window the ERP is slow at busy times.").as_deref(), Some("slow-network"));
    }

    #[test]
    fn a_complaint_about_nothing_on_the_network_finds_no_playbook() {
        assert_eq!(best("printer jams"), None);
        assert_eq!(best("the coffee machine is broken"), None);
        assert_eq!(best(""), None);
    }

    fn vocabulary(same: &[(&str, &[&str])]) -> Vocabulary {
        let mut same: BTreeMap<String, Vec<String>> = same.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect();
        for w in [NOT, OK, UNAFFECTED] {
            same.entry(w.to_string()).or_default();
        }
        Vocabulary { format: 1, actions: Vec::new(), secondary: Vec::new(), clause_breaks: vec!["but".into()], exact: Vec::new(), ignore: vec!["the".into()], same }
    }

    fn pb(id: &str, words: &[&str]) -> SymptomPlaybook {
        SymptomPlaybook { format: 1, id: id.into(), version: 1, title: id.into(), context: false, words: words.iter().map(|w| w.to_string()).collect(), hypotheses: Vec::new(), notes: Vec::new() }
    }

    #[test]
    fn the_playbook_with_the_most_of_the_complaint_wins() {
        let v = vocabulary(&[("not", &["no", "can't"]), ("slow", &["sluggish"])]);
        let m = Matcher::new(&v, &[pb("dhcp", &["dhcp", "no ip"]), pb("slow", &["slow"]), pb("large", &["large file", "stall"])]).unwrap();
        assert_eq!(m.best("Phones get NO IP from DHCP").map(|r| r.playbook).as_deref(), Some("dhcp"));
        assert_eq!(m.best("large files stall, the rest is sluggish").map(|r| r.playbook).as_deref(), Some("large"));
        assert!(m.best("the printer is out of paper").is_none());
    }

    #[test]
    fn a_vocabulary_or_playbook_that_cannot_be_read_one_way_is_refused() {
        let twice = vocabulary(&[("slow", &["sluggish"]), ("fast", &["sluggish"])]);
        assert!(Matcher::new(&twice, &[]).unwrap_err().contains("\"sluggish\" is read both as"));
        let v = vocabulary(&[("not", &["no"])]);
        assert!(Matcher::new(&v, &[pb("x", &["no"])]).unwrap_err().contains("says only that something fails"));
        assert!(Matcher::new(&v, &[pb("x", &["slow, then stops"])]).unwrap_err().contains("more than one clause"));
        assert!(Matcher::new(&v, &[pb("x", &["the"])]).unwrap_err().contains("no word the reader keeps"));
        let mut missing = vocabulary(&[]);
        missing.same.remove(OK);
        assert!(Matcher::new(&missing, &[]).unwrap_err().contains("`ok`"));
    }
}
