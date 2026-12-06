//! Symptom playbooks: what an engineer hears ("users get no address", "the
//! VPN is down") and the causes worth considering for it, most likely first,
//! each with why. One file per symptom in `resources/diagnose/symptoms/`,
//! versioned, written so field knowledge can be added to them. A run whose
//! complaint matches one favours its causes and says, for each, whether it
//! was found, ruled out, or could not be checked.
//!
//! A complaint is matched by what it says rather than by its exact words.
//! The complaint and every playbook's words are read the same way, by the
//! rules in `resources/diagnose/vocabulary.yaml`: a device's name read as
//! "device", split into clauses, each word cut to its stem, and the other
//! ways of saying a thing replaced by one word. A playbook's word is found
//! when all of its words stand close together in one clause of the
//! complaint, within twice its own length. Each word of the complaint found
//! that way counts for more the fewer playbooks use it, so a word every
//! playbook has decides nothing; a word that says what still works counts
//! double, since it is what narrows a problem down; a clause that only adds
//! to another ("too", "so ...") counts for half. The playbook with the most
//! wins. None is chosen below [`CONFIDENT`], when two tie, or when the
//! complaint names nothing on the network: one word that also fits a frozen
//! laptop or a wall clock says nothing about the network.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hypothesis {
    /// A cause id from `causes.yaml`.
    pub cause: String,
    pub why: String,
    /// The device classes it can be found on; empty for any. Dropped when
    /// no device reached is one of them.
    #[serde(default)]
    pub on: Vec<String>,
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
    /// Forms of `not` that belong to the word straight after them ("no IP").
    pub negates_next: Vec<String>,
    /// Ignored words that carry a `not` to the word after them: "aren't
    /// getting an IP" and "doesn't have an IP" are "no IP".
    pub negates_through: Vec<String>,
    /// Forms that mark a clause as adding to another.
    pub secondary: Secondary,
    /// Words that start a new clause.
    pub clause_breaks: Vec<String>,
    /// Words never cut to a stem.
    pub exact: Vec<String>,
    /// Words and phrases dropped once the forms are read.
    pub ignore: Vec<String>,
    /// Words that a number may follow without a space (VLAN20, Phase-1):
    /// such a word is that word and its number, not a device's name.
    pub numbered: Vec<String>,
    /// Words that name something on the network. A playbook is chosen only
    /// for a complaint with one.
    pub network: Vec<String>,
    /// Words that say something goes wrong: a clause with one does not say
    /// what still works ("works intermittently", "calls can drop").
    pub trouble: Vec<String>,
    /// Each word, and the forms read as it.
    pub same: BTreeMap<String, Vec<String>>,
}

/// Where a form that marks a clause as adding to another must stand.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secondary {
    /// Anywhere in the clause ("also", "as well").
    pub anywhere: Vec<String>,
    /// First in it ("so printing fails"; "so slow" only stresses a word).
    pub first: Vec<String>,
    /// Last in it ("the VPN is down too"; "too slow" only stresses a word).
    pub last: Vec<String>,
}

/// The lowest score a complaint's best playbook needs to be chosen: about
/// one word that five or six playbooks share. A complaint that names
/// nothing on the network is kept out by what it names, not by this.
pub const CONFIDENT: f64 = 1.75;

/// Something fails, is missing or is absent.
const NOT: &str = "not";
/// Something works.
const OK: &str = "ok";
/// Nobody is affected.
const UNAFFECTED: &str = "unaffected";
/// The reader's own marks, never words: a clause that adds to another,
/// wherever the form stands, only as its first word, or only as its last;
/// a phrase in `ignore`; and a `not` that belongs to the next word.
const ALSO: &str = "\u{1}also";
const ALSO_FIRST: &str = "\u{1}also-first";
const ALSO_LAST: &str = "\u{1}also-last";
const DROPPED: &str = "\u{1}dropped";
/// The word a device's name is read as.
const DEVICE: &str = "device";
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
    /// For each word: it is a `not` that belongs to the word after it,
    /// which only a playbook word with that word in it reads.
    bound: Vec<bool>,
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
    /// The complaint names something on the network.
    pub on_topic: bool,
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
    negates_next: BTreeSet<Vec<String>>,
    negates_through: BTreeSet<String>,
    numbered: BTreeSet<String>,
    network: BTreeSet<String>,
    trouble: BTreeSet<String>,
    books: Vec<Book>,
    weight: HashMap<String, f64>,
}

impl Matcher {
    /// Reads the vocabulary and every playbook's words; the first problem
    /// names the file and the word.
    pub fn new(vocabulary: &Vocabulary, playbooks: &[SymptomPlaybook]) -> Result<Matcher, String> {
        if vocabulary.format != 1 {
            return Err(format!(
                "vocabulary.yaml: format {} is not one this build reads",
                vocabulary.format
            ));
        }
        for w in [NOT, OK, UNAFFECTED] {
            if !vocabulary.same.contains_key(w) {
                return Err(format!(
                    "vocabulary.yaml: `same` has no `{w}`, which the matcher needs"
                ));
            }
        }
        let mut m = Matcher {
            forms: HashMap::new(),
            longest: 1,
            exact: vocabulary.exact.iter().cloned().collect(),
            ignore: BTreeSet::new(),
            breaks: vocabulary.clause_breaks.iter().cloned().collect(),
            actions: BTreeSet::new(),
            negates_next: BTreeSet::new(),
            negates_through: BTreeSet::new(),
            numbered: vocabulary
                .numbered
                .iter()
                .map(|w| w.to_lowercase())
                .collect(),
            network: BTreeSet::new(),
            trouble: BTreeSet::new(),
            books: Vec::new(),
            weight: HashMap::new(),
        };
        let add = |m: &mut Matcher, form: &str, to: &[String]| -> Result<(), String> {
            let key = m.key(form);
            if key.is_empty() {
                return Err(format!("vocabulary.yaml: \"{form}\" has no word in it"));
            }
            if let Some(was) = m.forms.get(&key) {
                if was != to {
                    return Err(format!(
                        "vocabulary.yaml: \"{form}\" is read both as \"{}\" and as \"{}\"",
                        was.join(" "),
                        to.join(" ")
                    ));
                }
            }
            m.longest = m.longest.max(key.len());
            m.forms.insert(key, to.to_vec());
            Ok(())
        };
        // One word is dropped as it stands; a phrase is dropped as a whole,
        // so "can you" goes and "can" alone is still read.
        for w in &vocabulary.ignore {
            match m.key(w).as_slice() {
                [] => {
                    return Err(format!(
                        "vocabulary.yaml: the ignored \"{w}\" has no word in it"
                    ))
                }
                [one] => {
                    m.ignore.insert(one.clone());
                }
                _ => add(&mut m, w, &[DROPPED.to_string()])?,
            }
        }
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
        for (marks, mark) in [
            (&vocabulary.secondary.anywhere, ALSO),
            (&vocabulary.secondary.first, ALSO_FIRST),
            (&vocabulary.secondary.last, ALSO_LAST),
        ] {
            for f in marks {
                add(&mut m, f, &[mark.to_string()])?;
            }
        }
        for f in &vocabulary.negates_next {
            let key = m.key(f);
            if m.forms
                .get(&key)
                .is_none_or(|to| to.len() != 1 || to[0] != NOT)
            {
                return Err(format!(
                    "vocabulary.yaml: \"{f}\" in `negates_next` is not a form of `{NOT}`"
                ));
            }
            m.negates_next.insert(key);
        }
        for w in &vocabulary.negates_through {
            match m.key(w).as_slice() {
                [one] if m.ignore.contains(one) => {
                    m.negates_through.insert(one.clone());
                }
                _ => {
                    return Err(format!(
                        "vocabulary.yaml: \"{w}\" in `negates_through` is not one word in `ignore`"
                    ))
                }
            }
        }
        let one_word = |m: &Matcher, list: &str, w: &str| -> Result<String, String> {
            match m.read(w).as_slice() {
                [c] if c.words.len() == 1 => Ok(c.words[0].clone()),
                _ => Err(format!(
                    "vocabulary.yaml: \"{w}\" in `{list}` is not read as one word"
                )),
            }
        };
        for a in &vocabulary.actions {
            let w = one_word(&m, "actions", a)?;
            m.actions.insert(w);
        }
        for n in &vocabulary.network {
            let w = one_word(&m, "network", n)?;
            m.network.insert(w);
        }
        for t in &vocabulary.trouble {
            let w = one_word(&m, "trouble", t)?;
            if [NOT, OK, UNAFFECTED].contains(&w.as_str()) {
                return Err(format!("vocabulary.yaml: \"{t}\" in `trouble` is read as `{w}`, which the matcher reads already"));
            }
            m.trouble.insert(w);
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
                terms.push(Term {
                    said: said.clone(),
                    words,
                });
            }
            m.books.push(Book {
                id: p.id.clone(),
                context: p.context,
                terms,
            });
        }
        let mut used: HashMap<String, usize> = HashMap::new();
        for b in &m.books {
            let words: BTreeSet<&String> = b.terms.iter().flat_map(|t| &t.words).collect();
            for w in words {
                *used.entry(w.clone()).or_default() += 1;
            }
        }
        let n = m.books.len() as f64;
        m.weight = used
            .into_iter()
            .map(|(w, df)| (w, (1.0 + n / df as f64).ln()))
            .collect();
        Ok(m)
    }

    /// A form as the reader looks it up: its words, lower case and stemmed.
    fn key(&self, form: &str) -> Vec<String> {
        tokens(&form.to_lowercase())
            .iter()
            .map(|t| self.stem(t))
            .collect()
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
        } else if s.ends_with('s') && !s.ends_with("ss") && !s.ends_with("us") && !s.ends_with("is")
        {
            s.truncate(s.len() - 1);
        }
        let undouble = |mut x: String| {
            let b = x.as_bytes();
            if b.len() >= 2 && b[b.len() - 1] == b[b.len() - 2] && !b"lsz".contains(&b[b.len() - 1])
            {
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
        let text = self
            .names_read(text)
            .to_lowercase()
            .replace('\u{2019}', "'");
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
            // Each word, and whether it is a `not` that belongs to the next.
            let mut words: Vec<(String, bool)> = Vec::new();
            let mut i = 0;
            while i < c.len() {
                let mut n = self.longest.min(c.len() - i);
                loop {
                    if n == 0 {
                        words.push((c[i].clone(), false));
                        i += 1;
                        break;
                    }
                    let key = &c[i..i + n];
                    if let Some(to) = self.forms.get(key) {
                        let binds = self.negates_next.contains(key);
                        words.extend(to.iter().map(|w| (w.clone(), binds && w == NOT)));
                        i += n;
                        break;
                    }
                    n -= 1;
                }
            }
            // A `not` that only ignored words stand between it and the next
            // word, one of them carrying it ("aren't getting an IP"),
            // belongs to that word.
            for i in 0..words.len() {
                if words[i].0 == NOT {
                    let between = words[i + 1..]
                        .iter()
                        .take_while(|(w, _)| w == DROPPED || self.ignore.contains(w));
                    if between
                        .clone()
                        .any(|(w, _)| self.negates_through.contains(w))
                        && i + 1 + between.count() < words.len()
                    {
                        words[i].1 = true;
                    }
                }
            }
            words.retain(|(w, _)| w != DROPPED && !self.ignore.contains(w));
            let last = words.len().saturating_sub(1);
            let secondary = words.iter().enumerate().any(|(i, (w, _))| {
                w == ALSO || (w == ALSO_FIRST && i == 0) || (w == ALSO_LAST && i == last)
            });
            words.retain(|(w, _)| !w.starts_with('\u{1}'));
            let bound: Vec<bool> = (0..words.len())
                .map(|i| {
                    words[i].0 == NOT
                        && words
                            .get(i + 1)
                            .is_some_and(|(next, _)| words[i].1 || self.actions.contains(next))
                })
                .collect();
            if !words.is_empty() {
                out.push(Clause {
                    words: words.into_iter().map(|(w, _)| w).collect(),
                    secondary,
                    bound,
                });
            }
        }
        out
    }

    /// It says what still works or that nobody is affected, and nothing in
    /// it fails or goes wrong.
    fn says_works(&self, clause: &Clause) -> bool {
        clause.words.iter().any(|w| w == OK || w == UNAFFECTED)
            && !clause
                .words
                .iter()
                .any(|w| w == NOT || self.trouble.contains(w))
    }

    /// Where one playbook word is found in one clause: the positions of its
    /// words, closest together, or none.
    fn find(&self, term: &Term, clause: &Clause) -> Option<Vec<usize>> {
        let c = &clause.words;
        let mut options: Vec<Vec<usize>> = Vec::new();
        for w in &term.words {
            let at: Vec<usize> = (0..c.len())
                .filter(|&i| &c[i] == w)
                // A `not` that belongs to the word after it is read only by
                // a playbook word that has that word.
                .filter(|&i| w != NOT || !clause.bound[i] || term.words.contains(&c[i + 1]))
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

    /// It names something on the network, in any clause: "ping to the
    /// server works but HTTPS hangs" names it where it says what works.
    fn names_network(&self, clauses: &[Clause]) -> bool {
        clauses
            .iter()
            .any(|c| c.words.iter().any(|w| self.network.contains(w)))
    }

    /// Every playbook the complaint says anything of, best first. A playbook
    /// whose words say only when a problem began is left out when another
    /// is confident.
    pub fn rank(&self, complaint: &str) -> Vec<Ranked> {
        let clauses = self.read(complaint);
        let has_primary = clauses.iter().any(|c| !c.secondary);
        let on_topic = self.names_network(&clauses);
        let mut out: Vec<(Ranked, bool)> = Vec::new();
        for book in &self.books {
            let mut covered: BTreeMap<(usize, usize), f64> = BTreeMap::new();
            let mut found = Vec::new();
            for term in &book.terms {
                let says_works = term.words.iter().any(|w| w == OK || w == UNAFFECTED);
                let factor = if term.words.iter().any(|w| w == OK) {
                    WORKS_WEIGHT
                } else {
                    1.0
                };
                for (ci, clause) in clauses.iter().enumerate() {
                    if self.says_works(clause) && !says_works {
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
                    w * f
                        * if clause.secondary && has_primary {
                            SECONDARY_WEIGHT
                        } else {
                            1.0
                        }
                })
                .sum();
            if score > 0.0 {
                out.push((
                    Ranked {
                        playbook: book.id.clone(),
                        score,
                        found,
                        on_topic,
                    },
                    book.context,
                ));
            }
        }
        if on_topic
            && out
                .iter()
                .any(|(r, context)| !context && r.score >= CONFIDENT)
        {
            out.retain(|(_, context)| !context);
        }
        out.sort_by(|(a, _), (b, _)| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.playbook.cmp(&b.playbook))
        });
        out.into_iter().map(|(r, _)| r).collect()
    }

    /// The playbook a complaint is best described by, when the complaint
    /// names something on the network and one playbook is confident and
    /// ahead of every other.
    pub fn best(&self, complaint: &str) -> Option<Ranked> {
        let mut ranked = self.rank(complaint).into_iter();
        let top = ranked
            .next()
            .filter(|r| r.on_topic && r.score >= CONFIDENT)?;
        // An exact tie says the complaint does not decide between them.
        if ranked
            .next()
            .is_some_and(|n| (top.score - n.score).abs() < 1e-9)
        {
            return None;
        }
        Some(top)
    }

    /// The text with every device's name read as "device", and a numbered
    /// network word as the word and its number (VLAN-20, WAN1: "VLAN 20",
    /// "WAN 1"), its punctuation kept.
    fn names_read(&self, text: &str) -> String {
        text.split_whitespace()
            .map(|raw| {
                let (Some(start), Some(last)) = (
                    raw.find(|c: char| c.is_ascii_alphanumeric()),
                    raw.rfind(|c: char| c.is_ascii_alphanumeric()),
                ) else {
                    return raw.to_string();
                };
                let core = &raw[start..=last];
                let core = core
                    .strip_suffix("'s")
                    .or_else(|| core.strip_suffix("\u{2019}s"))
                    .unwrap_or(core);
                if !is_name(core) {
                    return raw.to_string();
                }
                let letters = core.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
                let number = &core[letters.len()..];
                let number = number.strip_prefix('-').unwrap_or(number);
                let read = if !letters.is_empty()
                    && letters.bytes().all(|b| b.is_ascii_alphabetic())
                    && !number.is_empty()
                    && number.bytes().all(|b| b.is_ascii_digit())
                    && self.numbered.contains(&letters.to_lowercase())
                {
                    format!("{letters} {number}")
                } else {
                    DEVICE.to_string()
                };
                format!("{}{read}{}", &raw[..start], &raw[last + 1..])
            })
            .collect::<Vec<String>>()
            .join(" ")
    }
}

/// A word that is a device's name: a hyphen and a digit (CORE-2, acc-j1),
/// or capitals followed by digits (SW1).
fn is_name(word: &str) -> bool {
    let hyphenated = word.contains('-')
        && word
            .split('-')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    if hyphenated && word.bytes().any(|b| b.is_ascii_digit()) {
        return true;
    }
    let b = word.as_bytes();
    let caps = b.iter().take_while(|c| c.is_ascii_uppercase()).count();
    caps >= 2
        && caps < b.len()
        && b[caps].is_ascii_digit()
        && b[caps..]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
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
        .map(|t| {
            if t.len() > 2 {
                t.strip_suffix("'s").unwrap_or(t)
            } else {
                t
            }
        })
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
        matcher()
            .rank(text)
            .into_iter()
            .find(|r| r.playbook == playbook)
            .map(|r| r.score)
            .unwrap_or(0.0)
    }

    #[test]
    fn a_device_s_name_is_read_as_a_device_not_as_its_letters() {
        assert_eq!(
            words("LEAF-1's power supplies"),
            words("the device's power supplies")
        );
        assert_eq!(
            words("SSH to CORE-2 fails"),
            words("SSH to the device fails")
        );
        assert_eq!(words("SW1 rebooted"), words("the device rebooted"));
        assert_eq!(words("acc-j1 is down"), words("the device is down"));
        // 802.1X and an address are not names, and stay whole.
        assert_eq!(words("802.1X fails").len(), 1);
        assert!(words("the printer at 10.30.0.25 drops")
            .concat()
            .contains(&"25".to_string()));
    }

    #[test]
    fn a_numbered_network_word_is_not_a_device_s_name() {
        assert_eq!(words("VLAN-20 is down"), words("VLAN 20 is down"));
        assert_eq!(
            words("VLAN20 has no network"),
            words("VLAN 20 has no network")
        );
        assert_eq!(
            words("Phase-1 is not coming up"),
            words("Phase 1 is not coming up")
        );
        assert_eq!(words("WAN1 is down"), words("WAN 1 is down"));
        assert_eq!(words("AP3 is offline"), words("AP 3 is offline"));
        assert_eq!(best("VLAN-20 is down").as_deref(), Some("one-vlan-down"));
        assert_eq!(
            best("VLAN20 has no network").as_deref(),
            Some("one-vlan-down")
        );
        assert_eq!(
            best("Phase-1 is not coming up").as_deref(),
            Some("site-vpn-down")
        );
    }

    #[test]
    fn a_reboot_named_by_the_device_or_where_it_is_is_a_device_rebooting() {
        for c in [
            "CORE-1 rebooted overnight.",
            "SW1 reloaded at 3am.",
            "The core rebooted last night.",
            "The switch on floor 3 rebooted.",
            "The switch on the third floor crashed last night.",
        ] {
            assert_eq!(best(c).as_deref(), Some("device-rebooted"), "{c}");
        }
        // A computer or a program restarting is not a network device.
        assert_eq!(best("My laptop restarted on its own."), None);
    }

    #[test]
    fn a_request_or_a_possibility_is_not_what_still_works() {
        for (c, want) in [
            ("Can you check why the VPN keeps dropping?", "site-vpn-down"),
            (
                "Could you look into why the Wi-Fi keeps dropping?",
                "wifi-cannot-connect",
            ),
            (
                "Can someone look at the internet, it's down",
                "internet-down",
            ),
            (
                "Can you see why the switch rebooted last night?",
                "device-rebooted",
            ),
            ("Could you look at why the uplink is slow?", "slow-network"),
            (
                "Can you check the VPN to head office? It's down.",
                "site-vpn-down",
            ),
            (
                "Could you look at the wifi, nobody can connect.",
                "wifi-cannot-connect",
            ),
            ("Calls can drop several times a day.", "intermittent-drops"),
            (
                "Large files can take hours to copy and then stall.",
                "large-transfers-stall",
            ),
        ] {
            assert_eq!(best(c).as_deref(), Some(want), "{c}");
        }
    }

    #[test]
    fn a_clause_that_says_something_goes_wrong_is_not_what_still_works() {
        assert_eq!(
            best("The Wi-Fi works intermittently.").as_deref(),
            Some("wifi-cannot-connect")
        );
        assert_eq!(
            best("Users can browse the internet and the VPN keeps dropping.").as_deref(),
            Some("site-vpn-down")
        );
        // Traffic that goes through something is a path, not something working.
        assert!(!matcher().says_works(
            &matcher().read("their traffic now goes through the other distribution switch")[0]
        ));
        assert!(matcher().says_works(&matcher().read("small emails go through")[0]));
    }

    #[test]
    fn a_no_belongs_to_the_word_after_it() {
        assert_eq!(
            best("Users on VLAN 30 get no IP address.").as_deref(),
            Some("no-ip-address")
        );
        assert_eq!(
            best("Phones on the voice VLAN get no IP.").as_deref(),
            Some("no-ip-address")
        );
        assert_eq!(
            best("The guest VLAN has no network.").as_deref(),
            Some("one-vlan-down")
        );
        assert_eq!(best("VLAN 20 is down").as_deref(), Some("one-vlan-down"));
    }

    #[test]
    fn a_login_and_an_access_switch_are_read_as_what_they_are() {
        assert_eq!(
            best("Users can't log into the VPN.").as_deref(),
            Some("login-fails")
        );
        assert_eq!(
            best("I can't log into the switch.").as_deref(),
            Some("login-fails")
        );
        assert_eq!(
            best("Users get access denied on the switch").as_deref(),
            Some("login-fails")
        );
        assert_eq!(
            words("one of the access switches"),
            words("one of the switches")
        );
        assert_ne!(
            best("One of the access switches is down.").as_deref(),
            Some("cannot-reach-server")
        );
    }

    #[test]
    fn so_and_too_that_only_stress_a_word_do_not_make_a_clause_secondary() {
        assert!(!matcher().read("the network is so slow")[0].secondary);
        assert!(!matcher().read("the network is too slow")[0].secondary);
        assert!(matcher().read("the VPN is down too")[0].secondary);
        assert!(matcher().read("we can't open it internally either")[0].secondary);
        assert!(matcher().read("so printing fails")[0].secondary);
        assert_eq!(
            best("This afternoon the file server is so slow, users are complaining.").as_deref(),
            Some("slow-network")
        );
        assert_eq!(
            best("Since this morning, the network is so slow.").as_deref(),
            Some("slow-network")
        );
    }

    #[test]
    fn a_playbook_s_own_words_on_their_own_find_it() {
        for (c, want) in [
            ("connection refused", "new-connections-fail"),
            (
                "Connection refused when users open the portal.",
                "new-connections-fail",
            ),
            ("The access point is offline.", "wifi-cannot-connect"),
            ("Users keep getting disconnected.", "intermittent-drops"),
            ("keeps dropping", "intermittent-drops"),
        ] {
            assert_eq!(best(c).as_deref(), Some(want), "{c}");
        }
    }

    #[test]
    fn other_forms_of_a_word_read_as_it_and_unrelated_ones_do_not() {
        assert_eq!(
            best("The network is slower than usual.").as_deref(),
            Some("slow-network")
        );
        assert_eq!(
            best("The network has been slower since Monday.").as_deref(),
            Some("slow-network")
        );
        assert_eq!(
            best("cant reach the file server").as_deref(),
            Some("cannot-reach-server")
        );
        assert_eq!(best("phones wont boot").as_deref(), Some("phones-no-power"));
        assert_eq!(words("it isnt working"), words("it isn't working"));
        assert_eq!(best("My password expired."), None);
        assert_eq!(best("My email signature is missing."), None);
    }

    #[test]
    fn a_word_that_names_nothing_on_the_network_chooses_no_playbook() {
        for c in [
            "My laptop froze.",
            "The clock in the meeting room is wrong.",
            "My phone's battery is dead.",
            "The door access system is offline.",
            "My monitor was swapped yesterday.",
        ] {
            assert_eq!(best(c), None, "{c}");
        }
        // The same words about something on the network do.
        assert_eq!(
            best("The clock on the core switch is wrong.").as_deref(),
            Some("time-wrong")
        );
        assert_eq!(
            best("The desk phones are dead.").as_deref(),
            Some("phones-no-power")
        );
    }

    #[test]
    fn an_exact_tie_chooses_neither_playbook() {
        let v = vocabulary(&[("not", &["no"])]);
        // Enough other playbooks that a word two of them share weighs
        // more than the floor.
        let fillers: Vec<String> = (0..30).map(|i| format!("filler{i}")).collect();
        let mut books: Vec<SymptomPlaybook> =
            fillers.iter().map(|f| pb(f, &[f.as_str()])).collect();
        books.push(pb("b", &["vpn down"]));
        books.push(pb("a", &["vpn down"]));
        let m = Matcher::new(&v, &books).unwrap();
        let ranked = m.rank("the vpn is down");
        assert_eq!(ranked.len(), 2);
        assert!(
            ranked[0].score >= CONFIDENT && ranked[0].score == ranked[1].score,
            "{ranked:?}"
        );
        assert!(m.best("the vpn is down").is_none());
    }

    #[test]
    fn the_ways_of_saying_a_thing_read_the_same() {
        assert_eq!(words("drops"), words("dropping"));
        assert_eq!(words("it dropped"), words("it disconnects"));
        assert_eq!(
            words("can't reach the server"),
            words("unable to get to the servers")
        );
        assert_eq!(
            words("the server is unreachable"),
            words("the server can't be reached")
        );
        assert_eq!(words("Wi-Fi"), words("wireless"));
        // A word listed whole is not cut to a stem that another word shares.
        assert_ne!(words("monitoring"), words("monitor"));
    }

    #[test]
    fn a_complaint_is_split_into_clauses() {
        let read = matcher()
            .read("The web page works, but the client can't connect; the VPN is down too.");
        assert_eq!(read.len(), 3, "{read:?}");
        assert!(
            matcher().says_works(&read[0]) && !matcher().says_works(&read[1]),
            "{read:?}"
        );
        assert!(!read[1].secondary && read[2].secondary, "{read:?}");
    }

    #[test]
    fn what_still_works_is_not_the_complaint_and_narrows_it_down() {
        assert_eq!(score("the internet still works", "internet-down"), 0.0);
        assert_eq!(
            best("The branch's IPsec VPN went down an hour ago; the internet still works.")
                .as_deref(),
            Some("site-vpn-down")
        );
        assert_eq!(
            best("Ping works but the application won't load.").as_deref(),
            Some("ping-works-tcp-fails")
        );
    }

    #[test]
    fn a_word_is_not_read_across_a_not() {
        assert!(
            score("the VPN dropped and comes back", "intermittent-drops")
                > score("the VPN dropped and hasn't come back", "intermittent-drops")
        );
    }

    #[test]
    fn a_not_before_an_action_belongs_to_the_action() {
        assert_eq!(
            best("Devices on the guest VLAN are not being handed an address.").as_deref(),
            Some("no-ip-address")
        );
        assert!(
            score("the guest VLAN is down", "one-vlan-down")
                > score(
                    "the guest VLAN can't connect to the server",
                    "one-vlan-down"
                )
        );
    }

    #[test]
    fn a_change_is_the_complaint_only_when_nothing_else_is() {
        assert_eq!(
            best("Everything broke after last night's maintenance window.").as_deref(),
            Some("after-a-change")
        );
        assert_eq!(
            best("Since last night's change window the ERP is slow at busy times.").as_deref(),
            Some("slow-network")
        );
    }

    #[test]
    fn a_complaint_about_nothing_on_the_network_finds_no_playbook() {
        assert_eq!(best("printer jams"), None);
        assert_eq!(best("the coffee machine is broken"), None);
        assert_eq!(best(""), None);
    }

    fn vocabulary(same: &[(&str, &[&str])]) -> Vocabulary {
        let mut same: BTreeMap<String, Vec<String>> = same
            .iter()
            .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
            .collect();
        for w in [NOT, OK, UNAFFECTED] {
            same.entry(w.to_string()).or_default();
        }
        Vocabulary {
            format: 1,
            actions: Vec::new(),
            negates_next: Vec::new(),
            negates_through: Vec::new(),
            secondary: Secondary::default(),
            clause_breaks: vec!["but".into()],
            exact: Vec::new(),
            ignore: vec!["the".into()],
            numbered: Vec::new(),
            network: ["dhcp", "ip", "vpn", "file", "slow"]
                .map(String::from)
                .to_vec(),
            trouble: Vec::new(),
            same,
        }
    }

    fn pb(id: &str, words: &[&str]) -> SymptomPlaybook {
        SymptomPlaybook {
            format: 1,
            id: id.into(),
            version: 1,
            title: id.into(),
            context: false,
            words: words.iter().map(|w| w.to_string()).collect(),
            hypotheses: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn the_playbook_with_the_most_of_the_complaint_wins() {
        let v = vocabulary(&[("not", &["no", "can't"]), ("slow", &["sluggish"])]);
        let m = Matcher::new(
            &v,
            &[
                pb("dhcp", &["dhcp", "no ip"]),
                pb("slow", &["slow"]),
                pb("large", &["large file", "stall"]),
            ],
        )
        .unwrap();
        assert_eq!(
            m.best("Phones get NO IP from DHCP")
                .map(|r| r.playbook)
                .as_deref(),
            Some("dhcp")
        );
        assert_eq!(
            m.best("large files stall, the rest is sluggish")
                .map(|r| r.playbook)
                .as_deref(),
            Some("large")
        );
        assert!(m.best("the printer is out of paper").is_none());
    }

    #[test]
    fn a_vocabulary_or_playbook_that_cannot_be_read_one_way_is_refused() {
        let twice = vocabulary(&[("slow", &["sluggish"]), ("fast", &["sluggish"])]);
        assert!(Matcher::new(&twice, &[])
            .unwrap_err()
            .contains("\"sluggish\" is read both as"));
        let v = vocabulary(&[("not", &["no"])]);
        assert!(Matcher::new(&v, &[pb("x", &["no"])])
            .unwrap_err()
            .contains("says only that something fails"));
        assert!(Matcher::new(&v, &[pb("x", &["slow, then stops"])])
            .unwrap_err()
            .contains("more than one clause"));
        assert!(Matcher::new(&v, &[pb("x", &["the"])])
            .unwrap_err()
            .contains("no word the reader keeps"));
        let mut missing = vocabulary(&[]);
        missing.same.remove(OK);
        assert!(Matcher::new(&missing, &[]).unwrap_err().contains("`ok`"));
        let mut not_a_not = vocabulary(&[("not", &["no"])]);
        not_a_not.negates_next.push("zero".into());
        assert!(Matcher::new(&not_a_not, &[])
            .unwrap_err()
            .contains("is not a form of `not`"));
        let mut two_words = vocabulary(&[]);
        two_words.network.push("file server".into());
        assert!(Matcher::new(&two_words, &[])
            .unwrap_err()
            .contains("in `network` is not read as one word"));
    }
}
