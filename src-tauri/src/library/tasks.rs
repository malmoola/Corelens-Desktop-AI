//! The work in a document that is not written as Parts with numbered
//! lines: a manual whose steps are headings ("Step 5. …" under the
//! procedure they belong to), and a reference file whose headings name a
//! task each ("Task: …", "Procedure", "How to …"). What the document sets
//! beside a piece of work is kept with it: the values it uses, what to do
//! when it fails, how to go back.

use super::extract::Block;
use super::runbook::{
    classify, part_heading, step_line, steps_of, table_lines, without_section_number, Commands,
    Part, RawPart, Runbook, Step,
};

/// What a section beside the work is for, by how its heading ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Beside {
    Values,
    Trouble,
    Back,
}

/// "Procedure: Sign-in: Going back" → ("procedure: sign-in", "going back").
fn split_heading(text: &str) -> (String, String) {
    let t = without_section_number(text).to_lowercase();
    match t.rsplit_once(':') {
        Some((scope, own)) => (scope.trim().to_string(), own.trim().to_string()),
        None => (String::new(), t.trim().to_string()),
    }
}

fn beside(text: &str) -> Option<Beside> {
    let (_, own) = split_heading(text);
    let starts = |l: &[&str]| l.iter().any(|w| own.starts_with(w));
    if starts(&[
        "if it does not work",
        "if it doesn't work",
        "if something goes wrong",
        "if a step fails",
        "what goes wrong",
        "what can go wrong",
        "troubleshoot",
        "common errors",
        "known problems",
    ]) {
        Some(Beside::Trouble)
    } else if starts(&[
        "going back",
        "go back",
        "rollback",
        "roll back",
        "back out",
        "backout",
        "undo",
    ]) {
        Some(Beside::Back)
    } else if starts(&[
        "the values used",
        "values",
        "inputs",
        "prerequisites",
        "before you start",
        "what you need",
    ]) {
        Some(Beside::Values)
    } else {
        None
    }
}

/// "Task step 5. Save it" → ("5", "Save it"); "Step 2: …", "Step 3 – …".
fn step_heading(text: &str) -> Option<(String, String)> {
    let t = without_section_number(text);
    let t = match t.split_once(' ') {
        Some((w, rest)) if w.eq_ignore_ascii_case("task") => rest.trim_start(),
        _ => t,
    };
    let (word, rest) = t.split_once(' ')?;
    if !word.eq_ignore_ascii_case("step") {
        return None;
    }
    let n = rest
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .unwrap_or(rest.len());
    let id = rest[..n].trim_end_matches('.');
    let numbered = id.len() <= 6
        && id.chars().any(|c| c.is_ascii_digit())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
        && id.chars().filter(char::is_ascii_alphabetic).count() <= 1;
    let title = rest[n..].trim_start_matches([' ', ':', ')', '–', '—', '-']);
    numbered.then(|| (id.to_string(), title.trim().to_string()))
}

/// Whether a heading names a piece of work.
fn is_task(text: &str) -> bool {
    let t = without_section_number(text).to_lowercase();
    if t.starts_with("how to use this") || t.starts_with("how to read this") {
        return false;
    }
    [
        "task",
        "procedure",
        "how to",
        "runbook",
        "steps",
        "instructions",
    ]
    .iter()
    .any(|w| {
        t.strip_prefix(w)
            .is_some_and(|r| r.is_empty() || r.starts_with([':', ' ', '.', '–', '—', '-']))
    }) && beside(text).is_none()
}

/// A heading with what stands under it before the next heading.
struct Section<'a> {
    level: u8,
    title: &'a str,
    blocks: Vec<&'a Block>,
    /// The nearest shallower heading before it.
    parent: Option<usize>,
}

/// The most headings a document is walked as steps with, and the most lines
/// one part is given from the sections beside it. No procedure comes near
/// either; past them the document is searched and read as any other.
const MOST_HEADINGS: usize = 2_000;
const MOST_BESIDE: usize = 2_000;

fn outline(blocks: &[Block]) -> Vec<Section<'_>> {
    let mut out: Vec<Section<'_>> = Vec::new();
    let headings = blocks
        .iter()
        .filter(|b| matches!(b, Block::Heading { .. }))
        .count();
    if headings > MOST_HEADINGS {
        return out;
    }
    for b in blocks {
        match b {
            Block::Heading { level, text } => {
                let parent = out.iter().rposition(|s| s.level < *level);
                out.push(Section {
                    level: *level,
                    title: text,
                    blocks: Vec::new(),
                    parent,
                });
            }
            b => {
                if let Some(s) = out.last_mut() {
                    s.blocks.push(b);
                }
            }
        }
    }
    out
}

fn is_under(all: &[Section<'_>], mut i: usize, above: usize) -> bool {
    while let Some(p) = all[i].parent {
        if p == above {
            return true;
        }
        i = p;
    }
    false
}

fn plain(b: &Block) -> Vec<String> {
    match b {
        Block::Heading { text, .. } | Block::Para { text, .. } => vec![text.clone()],
        Block::Table { rows } => table_lines(rows),
    }
}

/// Section `i` with every section under it, its beside-sections left out.
fn whole<'a>(all: &[Section<'a>], i: usize) -> Vec<Block> {
    let mut out: Vec<Block> = all[i].blocks.iter().map(|b| (*b).clone()).collect();
    let mut left_out: Vec<usize> = Vec::new();
    for j in i + 1..all.len() {
        if all[j].level <= all[i].level {
            break;
        }
        if beside(all[j].title).is_some() || left_out.iter().any(|a| is_under(all, j, *a)) {
            left_out.push(j);
            continue;
        }
        out.push(Block::Para {
            text: all[j].title.to_string(),
            mono: false,
        });
        out.extend(all[j].blocks.iter().map(|b| (*b).clone()));
    }
    out
}

/// The document's name for itself: the one its first lines give, else its
/// first heading.
fn title_of(blocks: &[Block], fallback: &str) -> String {
    let given = blocks
        .iter()
        .take_while(|b| !matches!(b, Block::Heading { .. }))
        .find_map(|b| match b {
            Block::Para { text, mono: false } => text.strip_prefix("title:").map(str::trim),
            _ => None,
        });
    given
        .or_else(|| {
            blocks.iter().find_map(|b| match b {
                Block::Heading { text, .. }
                    if !is_task(text)
                        && beside(text).is_none()
                        && part_heading(text).is_none()
                        && !text.to_lowercase().starts_with("how to use") =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
        })
        .filter(|t| !t.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

/// Gives each part the sections that stand beside it: those that name the
/// same procedure, or, where the heading names none, those under the same
/// heading as the part or under the part itself.
fn attach(all: &[Section<'_>], parts: &mut [(usize, Part)]) {
    for (i, s) in all.iter().enumerate() {
        let Some(kind) = beside(s.title) else {
            continue;
        };
        let scope = split_heading(s.title).0;
        let lines: Vec<String> = whole(all, i)
            .iter()
            .flat_map(plain)
            .take(MOST_BESIDE)
            .collect();
        for (at, part) in parts.iter_mut() {
            if part.intro.len() + part.trouble.len() + part.rollback.len() > MOST_BESIDE {
                continue;
            }
            let same = if scope.is_empty() {
                s.parent == all[*at].parent || is_under(all, i, *at)
            } else {
                without_section_number(all[*at].title)
                    .to_lowercase()
                    .strip_prefix(&scope)
                    .is_some_and(|r| r.is_empty() || r.starts_with([':', ' ']))
            };
            if same {
                match kind {
                    Beside::Values => part.intro.extend(lines.iter().cloned()),
                    Beside::Trouble => part.trouble.extend(lines.iter().cloned()),
                    Beside::Back => part.rollback.extend(lines.iter().cloned()),
                }
            }
        }
    }
}

/// Two parts of one name are told apart, since progress is kept by name.
fn finish(blocks: &[Block], fallback: &str, parts: Vec<(usize, Part)>) -> Option<Runbook> {
    let mut parts: Vec<Part> = parts.into_iter().map(|(_, p)| p).collect();
    for i in 1..parts.len() {
        let n = 1 + parts[..i].iter().filter(|p| p.id == parts[i].id).count();
        if n > 1 {
            parts[i].title = format!("{} ({n})", parts[i].title);
        }
    }
    (!parts.is_empty()).then(|| Runbook {
        title: title_of(blocks, fallback),
        parts,
    })
}

fn named(title: &str) -> Part {
    let title = without_section_number(title).to_string();
    Part {
        id: title.clone(),
        group: String::new(),
        title,
        intro: Vec::new(),
        steps: Vec::new(),
        rollback: Vec::new(),
        trouble: Vec::new(),
    }
}

/// A line's label, where it opens with one: "**Undo:** …" → "undo".
fn label(text: &str) -> Option<String> {
    let (l, _) = text.trim_start_matches(['*', '_']).split_once(':')?;
    let l = l.trim_end_matches(['*', '_']).trim();
    (l.len() < 24).then(|| l.to_lowercase())
}

/// A step's commands and its other lines; what is numbered inside it is
/// how it is done, and no step of its own. Commands under "Undo:" are how
/// the step is taken back: kept with its notes, and never among the
/// commands it runs.
fn fill(step: &mut Step, blocks: &[Block]) {
    let mut buf: Vec<String> = Vec::new();
    let mut undo = false;
    let flush = |step: &mut Step, buf: &mut Vec<String>| {
        if !buf.is_empty() {
            let lines = std::mem::take(buf);
            step.commands.push(Commands {
                kind: classify(&lines),
                lines,
            });
        }
    };
    for b in blocks {
        match b {
            Block::Para { text, mono: true } if undo => step.notes.push(format!("    {text}")),
            Block::Para { text, mono: true } => buf.push(text.clone()),
            b => {
                flush(step, &mut buf);
                if let Some(l) = match b {
                    Block::Para { text, .. } => label(text),
                    _ => None,
                } {
                    undo = ["undo", "rollback", "roll back", "going back"]
                        .iter()
                        .any(|w| l.starts_with(w));
                }
                step.notes.extend(plain(b));
            }
        }
    }
    flush(step, &mut buf);
}

/// A document whose steps are headings, each part being the heading they
/// stand under. One whose steps stand under Part headings is read as Parts.
pub fn by_step_headings(blocks: &[Block], fallback: &str) -> Option<Runbook> {
    let all = outline(blocks);
    let steps: Vec<(usize, usize, String, String)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let (id, title) = step_heading(s.title)?;
            Some((i, s.parent?, id, title))
        })
        .collect();
    let in_parts = |p: usize| part_heading(all[p].title).is_some();
    if steps.len() < 2 || steps.iter().all(|(_, p, _, _)| in_parts(*p)) {
        return None;
    }
    let mut parts: Vec<(usize, Part)> = Vec::new();
    for (i, parent, id, title) in steps {
        if parts.last().is_none_or(|(at, _)| *at != parent) {
            let mut part = named(all[parent].title);
            part.intro = all[parent].blocks.iter().flat_map(|b| plain(b)).collect();
            parts.push((parent, part));
        }
        let mut step = Step {
            id,
            devices: super::runbook::devices_of(&title),
            title,
            commands: Vec::new(),
            notes: Vec::new(),
        };
        fill(&mut step, &whole(&all, i));
        parts.last_mut().expect("just pushed").1.steps.push(step);
    }
    attach(&all, &mut parts);
    finish(blocks, fallback, parts)
}

/// A document whose headings name a task each. A task with numbered lines
/// has those steps, one with commands has a step for each block of them,
/// and one that only says what to do is a single step done by hand.
pub fn by_task_headings(blocks: &[Block], fallback: &str) -> Option<Runbook> {
    let all = outline(blocks);
    let tasks: Vec<usize> = (0..all.len())
        .filter(|i| is_task(all[*i].title))
        .filter(|i| !(i + 1..all.len()).any(|j| is_task(all[j].title) && is_under(&all, j, *i)))
        .collect();
    let mut parts: Vec<(usize, Part)> = Vec::new();
    let mut real = false;
    for i in tasks {
        let mut own = whole(&all, i);
        // What goes wrong, said in the task itself.
        let mut trouble = Vec::new();
        if let Some(at) = own.iter().position(|b| {
            matches!(b, Block::Para { text, mono: false }
                if text.len() < 60 && beside(text.trim_end_matches(':')) == Some(Beside::Trouble))
        }) {
            trouble = own.split_off(at)[1..].iter().flat_map(plain).collect();
        }
        if own.is_empty() {
            continue;
        }
        let what = named(all[i].title);
        let does = split_heading_kept(all[i].title);
        if matches!(own.first(), Some(Block::Para { mono: true, .. })) {
            own.insert(
                0,
                Block::Para {
                    text: does.clone(),
                    mono: false,
                },
            );
        }
        real |= own.iter().any(|b| match b {
            Block::Para { mono: true, .. } => true,
            Block::Para { text, .. } => step_line(text).is_some(),
            _ => false,
        });
        let mut part = steps_of(RawPart {
            id: what.id,
            group: String::new(),
            title: what.title,
            blocks: own,
            parent: 0,
        });
        if part.steps.is_empty() {
            part.steps.push(Step {
                id: "1".into(),
                devices: Vec::new(),
                title: does,
                commands: Vec::new(),
                notes: std::mem::take(&mut part.intro),
            });
        }
        part.trouble = trouble;
        parts.push((i, part));
    }
    if !real {
        return None;
    }
    attach(&all, &mut parts);
    finish(blocks, fallback, parts)
}

/// "Task: make the group" → "make the group"; any other heading whole.
fn split_heading_kept(text: &str) -> String {
    let t = without_section_number(text);
    match t.split_once(':') {
        Some((w, rest)) if !w.contains(' ') && !rest.trim().is_empty() => rest.trim().to_string(),
        _ => t.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::runbook::CmdKind;
    use super::*;

    #[test]
    fn a_step_heading_is_told_from_a_sentence() {
        let some = |id: &str, t: &str| Some((id.to_string(), t.to_string()));
        assert_eq!(step_heading("Task step 5. Save it"), some("5", "Save it"));
        assert_eq!(step_heading("Step 2: Export"), some("2", "Export"));
        assert_eq!(step_heading("STEP 3b – Check"), some("3b", "Check"));
        assert_eq!(step_heading("4.1 Step 1.2 Go"), some("1.2", "Go"));
        assert_eq!(step_heading("Step by step"), None);
        assert_eq!(step_heading("Steps"), None);
        assert_eq!(step_heading("Step back"), None);
    }

    #[test]
    fn a_heading_names_work_only_when_it_says_so() {
        for t in ["Task: x", "Procedure", "2.1 How to swap a unit", "Steps"] {
            assert!(is_task(t), "{t}");
        }
        for t in [
            "Taskforce",
            "Design",
            "How to use this file",
            "Procedure: A: Going back",
        ] {
            assert!(!is_task(t), "{t}");
        }
    }

    #[test]
    fn commands_under_a_heading_step_keep_their_kind() {
        let mut s = Step {
            id: "1".into(),
            title: String::new(),
            devices: Vec::new(),
            commands: Vec::new(),
            notes: Vec::new(),
        };
        fill(
            &mut s,
            &[Block::Para {
                text: "configure".into(),
                mono: true,
            }],
        );
        assert_eq!(s.commands[0].kind, CmdKind::Config);
    }
}
