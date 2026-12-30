//! The forms of a command one answer has tried on each device.
//!
//! A device that does not take a command is asked another form of it, and
//! that has to end: a line a device refused is not sent to it again in the
//! same answer, and after a few refusals in a row on one device the model
//! is told to stop trying forms and report what it tried. A model that goes
//! on all the same is no longer sent to that device in this answer. A
//! command the device takes starts the count again; its help (`?`) does
//! not, or a model asking for help between forms would never be stopped.

use std::collections::BTreeMap;

use crate::mcp::show;

/// The tool whose commands are counted.
pub const TOOL: &str = "run_show_command";

/// How many commands in a row a device may refuse before the model is told
/// to stop trying forms on it.
pub const MAX_FORMS: usize = 4;

/// How many in a row end the trying: nothing more is sent to that device
/// in this answer.
pub const MAX_REFUSED: usize = 8;

/// What one answer has had refused by the devices.
#[derive(Debug, Default)]
pub struct Tried {
    /// Device and line, as [`key`] writes them, that a device did not take.
    refused: Vec<(String, String)>,
    /// Refusals in a row, per device.
    in_a_row: BTreeMap<String, usize>,
}

/// A device and a line as they are compared: the case and the spacing a
/// device does not tell apart left out, and the first word written out.
fn key(target: &str, command: &str) -> (String, String) {
    let line = show::chat::written_out(command)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (target.trim().to_lowercase(), line)
}

impl Tried {
    /// Why a command is not sent, where this answer has already had it
    /// refused by that device, or has had enough refused there in a row.
    pub fn not_again(&self, target: &str, command: &str) -> Option<String> {
        let (device, line) = key(target, command);
        let name = target.trim();
        if self.in_a_row.get(&device).copied().unwrap_or(0) >= MAX_REFUSED {
            return Some(format!("Not sent: {name} did not take {MAX_REFUSED} commands in a row in this answer, so nothing more is sent to it now. Tell the engineer each form you tried and what the device answered to each."));
        }
        self.refused.contains(&(device, line)).then(|| format!("Not sent: {name} was sent this exact line earlier in this answer and did not take it, and it will not take it now. Send a different form (its `?` help lists what it takes), or go on without it and say what was tried."))
    }

    /// Takes note of a result. Where a device has refused [`MAX_FORMS`]
    /// commands in a row, what is added to the result.
    pub fn result(
        &mut self,
        target: &str,
        command: &str,
        is_error: bool,
        text: &str,
    ) -> Option<String> {
        let (device, line) = key(target, command);
        if !is_error {
            // The device's own help answers whatever came before it: only
            // a command the device took starts the count again.
            if !line.ends_with('?') {
                self.in_a_row.remove(&device);
            }
            return None;
        }
        // Any other failure (no login, no answer) says nothing of the form.
        if !text.contains(show::NOT_TAKEN) {
            return None;
        }
        if !self.refused.contains(&(device.clone(), line.clone())) {
            self.refused.push((device.clone(), line));
        }
        let n = self.in_a_row.entry(device).or_insert(0);
        *n += 1;
        (*n >= MAX_FORMS).then(|| format!("\n[Corelens: that is {n} commands in a row that {} did not take. Stop trying forms of this one: go on with what you have, and tell the engineer each form you tried and what the device answered to each.]", target.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_for_help_between_forms_does_not_start_the_count_again() {
        let mut t = Tried::default();
        let mut told = Vec::new();
        for n in 0..MAX_REFUSED {
            let bad = format!("show example form{n}");
            assert_eq!(t.not_again("SW1", &bad), None, "{n}");
            told.push(t.result("SW1", &bad, true, &refusal(&bad)).is_some());
            // The help answers, as it always does.
            assert_eq!(
                t.result("SW1", "show example ?", false, "form  A form"),
                None
            );
        }
        // Told to stop from the fourth on, and then sent nothing more.
        assert_eq!(
            told,
            (0..MAX_REFUSED)
                .map(|n| n + 1 >= MAX_FORMS)
                .collect::<Vec<_>>()
        );
        assert!(t.not_again("SW1", "show example another").is_some());
        // A command the device took does start it again.
        let mut t = Tried::default();
        for n in 0..MAX_FORMS - 1 {
            let bad = format!("show example form{n}");
            t.result("SW1", &bad, true, &refusal(&bad));
        }
        assert_eq!(t.result("SW1", "show version", false, "ok"), None);
        assert_eq!(
            t.result("SW1", "show example x", true, &refusal("show example x")),
            None
        );
    }

    fn refusal(line: &str) -> String {
        format!(
            "SW1 (192.0.2.1) · Cisco IOS / IOS-XE {} `{line}`: it does not know the command.",
            show::NOT_TAKEN
        )
    }

    #[test]
    fn a_line_a_device_refused_is_not_sent_to_it_again() {
        let mut t = Tried::default();
        assert_eq!(t.not_again("SW1", "show ip interfce brief"), None);
        assert_eq!(
            t.result(
                "SW1",
                "show ip interfce brief",
                true,
                &refusal("show ip interfce brief")
            ),
            None
        );
        // The same line however it is spaced, cased or shortened.
        for again in [
            "show ip interfce brief",
            " SHOW  ip interfce   brief ",
            "sh ip interfce brief",
        ] {
            let why = t.not_again("sw1", again).expect(again);
            assert!(
                why.starts_with("Not sent: sw1 was sent this exact line"),
                "{why}"
            );
        }
        // Another form, and the same line on another device, are sent.
        assert_eq!(t.not_again("SW1", "show ip interface brief"), None);
        assert_eq!(t.not_again("SW2", "show ip interfce brief"), None);
    }

    #[test]
    fn only_a_device_s_refusal_counts() {
        let mut t = Tried::default();
        for _ in 0..20 {
            assert_eq!(
                t.result(
                    "SW1",
                    "show version",
                    true,
                    "192.0.2.1 did not answer within 10s."
                ),
                None
            );
        }
        assert_eq!(t.not_again("SW1", "show version"), None);
    }

    #[test]
    fn after_a_few_refusals_in_a_row_the_model_is_told_to_stop_and_then_stopped() {
        let mut t = Tried::default();
        for i in 1..MAX_FORMS {
            let line = format!("show form{i}");
            assert_eq!(t.not_again("SW1", &line), None);
            assert_eq!(t.result("SW1", &line, true, &refusal(&line)), None, "{i}");
        }
        for i in MAX_FORMS..=MAX_REFUSED {
            let line = format!("show form{i}");
            assert_eq!(t.not_again("SW1", &line), None, "{i}");
            let told = t.result("SW1", &line, true, &refusal(&line)).expect("told");
            assert!(
                told.contains(&format!(
                    "that is {i} commands in a row that SW1 did not take"
                )),
                "{told}"
            );
            assert!(told.contains("Stop trying forms"), "{told}");
        }
        let stopped = t.not_again("SW1", "show something else").expect("stopped");
        assert!(
            stopped.contains("nothing more is sent to it now"),
            "{stopped}"
        );
        // Another device is not held to it.
        assert_eq!(t.not_again("SW2", "show something else"), None);
    }

    #[test]
    fn a_command_the_device_takes_starts_the_count_again() {
        let mut t = Tried::default();
        for i in 1..MAX_FORMS {
            let line = format!("show form{i}");
            t.result("SW1", &line, true, &refusal(&line));
        }
        assert_eq!(
            t.result("SW1", "show version", false, "Output (3 lines)"),
            None
        );
        assert_eq!(
            t.result("SW1", "show other", true, &refusal("show other")),
            None,
            "one refusal after an answer is the first of its run"
        );
        // What was refused before stays refused.
        assert!(t.not_again("SW1", "show form1").is_some());
    }
}
