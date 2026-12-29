//! The parts a plan is run in, and the document of where it stands.
//!
//! A long job drifts when it is carried as one stretch. So a plan is cut
//! into parts of a few steps, each part is checked before the next begins,
//! and where the job stands is written down after every step: what is done,
//! what is under way, what must hold, what was decided. That document, and
//! not the memory of a conversation, is what the next part starts from.

use super::model::{Plan, PlanStatus, Step, StepRecord, StepStatus};

/// The most steps in one part.
pub const MOST_IN_A_PART: usize = 7;

/// A part's name, or none where a model gave a step's own number instead:
/// every step would be a part, reviewed and committed by itself.
fn named(part: &str) -> &str {
    let part = part.trim();
    let of_a_step = part
        .get(..4)
        .is_some_and(|w| w.eq_ignore_ascii_case("step"))
        && part[4..].contains(|c: char| c.is_ascii_digit())
        && !part[4..].contains(char::is_alphabetic);
    if of_a_step {
        ""
    } else {
        part
    }
}

/// The part each step is run in, from nought: as the document's own parts
/// group them, a long one cut into pieces of nearly the same size.
pub fn parts(steps: &[Step]) -> Vec<usize> {
    let mut out = Vec::with_capacity(steps.len());
    let mut part = 0;
    let mut from = 0;
    while from < steps.len() {
        let same = steps[from..]
            .iter()
            .take_while(|s| named(&s.part) == named(&steps[from].part))
            .count();
        let pieces = same.div_ceil(MOST_IN_A_PART);
        for i in 0..same {
            // The first pieces take one more where they do not divide.
            out.push(part + i * pieces / same);
        }
        part += pieces;
        from += same;
    }
    out
}

fn line(n: usize, s: &StepRecord) -> String {
    let repair = if s.repair { " (repair)" } else { "" };
    format!(
        "{}. {}: {}{repair}",
        n + 1,
        s.step.device,
        s.step.title.trim()
    )
}

/// Where a plan stands, as the assistant and the engineer both read it.
pub fn state(p: &Plan) -> String {
    let of = |want: &[StepStatus]| -> Vec<String> {
        p.steps
            .iter()
            .enumerate()
            .filter(|(_, s)| want.contains(&s.status))
            .map(|(n, s)| {
                let why = s.message.trim();
                if why.is_empty() || s.status == StepStatus::Done {
                    line(n, s)
                } else {
                    format!("{}: {why}", line(n, s))
                }
            })
            .collect()
    };
    let list = |title: &str, items: Vec<String>| {
        if items.is_empty() {
            format!("## {title}\nnone\n")
        } else {
            format!(
                "## {title}\n{}\n",
                items
                    .iter()
                    .map(|i| format!("- {i}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        }
    };
    let last = p.steps.iter().map(|s| s.part_no).max().unwrap_or(0) + 1;
    let at = p
        .steps
        .iter()
        .find(|s| s.status != StepStatus::Done)
        .map_or(last, |s| s.part_no + 1);
    let mut out = format!(
        "# {} ({})\nStatus: {}. Part {at} of {last}.\n{}\n",
        p.title.trim(),
        p.id,
        match p.status {
            PlanStatus::Pending => "waiting for the engineer's approval",
            PlanStatus::Denied => "denied; nothing was sent",
            PlanStatus::TimedOut => "not decided in time; nothing was sent",
            PlanStatus::Running => "running",
            PlanStatus::Review => "a part is done; waiting for the engineer to continue it",
            PlanStatus::Stopped => "stopped at a failed step",
            PlanStatus::Repair => "a repair waits for the engineer's approval",
            PlanStatus::Done => "done; every step passed its check",
            PlanStatus::Interrupted => "interrupted when Corelens closed",
            PlanStatus::TakenBack => "taken back by the engineer, as far as each step says",
        },
        p.note.trim()
    );
    out.push_str(&list("Completed", of(&[StepStatus::Done])));
    out.push_str(&list("In progress", of(&[StepStatus::Running])));
    out.push_str(&list(
        "Failed",
        of(&[StepStatus::Failed, StepStatus::UndoFailed]),
    ));
    out.push_str(&list(
        "Still to do",
        of(&[StepStatus::Pending, StepStatus::NotRun]),
    ));
    let undone = of(&[StepStatus::Undone]);
    if !undone.is_empty() {
        out.push_str(&list("Taken back", undone));
    }
    out.push_str(&list("Constraints", p.constraints.clone()));
    out.push_str(&list("Decisions", p.decisions.clone()));
    out
}

#[cfg(test)]
mod tests {
    use super::super::model::StepKind;
    use super::*;

    fn steps(parts: &[(&str, usize)]) -> Vec<Step> {
        parts
            .iter()
            .flat_map(|(part, n)| {
                (0..*n).map(|i| Step {
                    device: "SW1".into(),
                    title: format!("step {i}"),
                    part: part.to_string(),
                    kind: StepKind::Check,
                    commands: Vec::new(),
                    check: vec!["show version".into()],
                    expect: Vec::new(),
                    undo: Vec::new(),
                    undo_note: String::new(),
                    source: "guide.md".into(),
                    save_as: String::new(),
                    login: String::new(),
                })
            })
            .collect()
    }

    #[test]
    fn a_part_holds_at_most_seven_steps_and_never_two_of_the_document_s_parts() {
        assert_eq!(parts(&steps(&[("A", 3), ("B", 2)])), [0, 0, 0, 1, 1]);
        let thirty = parts(&steps(&[("", 30)]));
        let sizes: Vec<usize> = (0..=*thirty.last().unwrap())
            .map(|p| thirty.iter().filter(|x| **x == p).count())
            .collect();
        assert_eq!(sizes, [6, 6, 6, 6, 6]);
        let eight = parts(&steps(&[("A", 8), ("B", 1)]));
        assert_eq!(eight, [0, 0, 0, 0, 1, 1, 1, 1, 2]);
        assert!(parts(&[]).is_empty());
        // A step's own number is no part: these go in one commit.
        let numbered = steps(&[("Step 6", 1), ("step 7.", 1), ("", 1), ("Part B", 1)]);
        assert_eq!(parts(&numbered), [0, 0, 0, 1]);
        for part in ["Steps to take", "Step 2: Windows server", "Step by step"] {
            assert_eq!(named(part), part);
        }
    }
}
