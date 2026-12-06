//! What a Cisco ASA is asked before Corelens changes it, and when it is
//! refused.
//!
//! A change is made only on a unit in single-context mode that is not the
//! standby of a failover pair. In multiple-context mode the configuration
//! read and the lines typed belong to one context, or to the system space,
//! and which one a session lands in is not what a proposal shows; a
//! standby unit takes its configuration from the active one, which would
//! overwrite a change typed there. Both are read in every session that
//! would write, with `show mode` and `show failover`, right after the
//! version: anything those answers do not positively say is refused, never
//! guessed.
//!
//! **Built from Cisco's documentation** (the ASA command reference's
//! `show mode` and `show failover`), as the other procedures are; not yet
//! met on an ASA. The rest of the procedure leans on less than that: how
//! an access list numbers its entries for `line N` (an entry typed with it
//! goes before the N-th, remarks taking line numbers too), that a list
//! which loses its last entry loses its `access-group` binding, and the
//! questions `copy running-config disk0:/…` asks (the source and
//! destination file names, then a `[confirm]` before overwriting a file
//! already there) were taken from search results and posted sessions, not
//! from an ASA's own output. [`verified_against_hardware`] is `false` until
//! they have been.

/// Whether the ASA procedure has met an ASA: `false`. It was built from
/// documentation and search results, and the fake ASA it is tested on
/// replies as those say, reconstructed, not captured. What earns `true`:
/// a change and its rollback run end to end on a lab ASA in single-context
/// mode, with the copy's prompts (a fresh file and one already there),
/// `show running-config access-list` after an entry typed with `line N`
/// beside a remark, and the configuration after a list's last entry is
/// removed, captured and put in the fake's place; say which unit in the
/// commit.
pub fn verified_against_hardware() -> bool {
    false
}

/// The reads that tell a unit Corelens may change, in the order sent.
pub const STANDING: [&str; 2] = ["show mode", "show failover"];

/// Why a change is refused on this unit, from what `show mode` and `show
/// failover` printed; `None` for a unit in single-context mode that is
/// either not in a failover pair or the active unit of one.
pub fn refusal(mode: &str, failover: &str) -> Option<String> {
    let mode_line = mode
        .lines()
        .map(str::trim)
        .find(|l| l.to_ascii_lowercase().starts_with("security context mode:"));
    match mode_line.map(|l| l.split(':').nth(1).unwrap_or("").trim().to_ascii_lowercase()) {
        Some(m) if m == "single" => {}
        Some(m) if m == "multiple" => {
            return Some("`show mode` says it runs in multiple-context mode, and Corelens changes an ASA only in single-context mode, where the configuration it reads is the one the lines change".into());
        }
        _ => return Some("`show mode` did not say it runs in single-context mode, and Corelens changes an ASA only where it does".into()),
    }
    let lines: Vec<String> = failover
        .lines()
        .map(|l| l.trim().to_ascii_lowercase())
        .collect();
    if lines.iter().any(|l| l == "failover off") {
        return None;
    }
    if !lines.iter().any(|l| l == "failover on") {
        return Some("`show failover` did not say whether failover is on, so whether this is the standby unit cannot be told".into());
    }
    // `This host: Primary - Active` / `This host: Secondary - Standby Ready`.
    let this = lines
        .iter()
        .find_map(|l| l.strip_prefix("this host:").map(str::trim));
    match this.and_then(|t| t.rsplit_once(" - ").map(|(_, state)| state.trim().to_string())) {
        Some(state) if state == "active" => None,
        Some(state) if state.starts_with("standby") => Some(format!("`show failover` says this unit is the standby of its failover pair ({state}), whose configuration comes from the active unit; make the change on the active unit")),
        Some(state) => Some(format!("`show failover` says this unit is {state}, neither active nor standby, and Corelens changes only the active unit")),
        None => Some("`show failover` says failover is on but not whether this unit is the active one".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINGLE: &str = "Security context mode: single \n";

    #[test]
    fn the_procedure_says_it_has_not_met_an_asa() {
        assert!(
            !verified_against_hardware(),
            "built from documentation and search results until a lab ASA answers"
        );
    }

    #[test]
    fn only_a_single_context_unit_alone_or_active_is_changed() {
        assert_eq!(
            refusal(SINGLE, "Failover Off\nFailover unit Primary\n"),
            None
        );
        assert_eq!(refusal(SINGLE, "Failover On\nFailover unit Primary\nThis host: Primary - Active\n  Active time: 100 (sec)\nOther host: Secondary - Standby Ready\n"), None);
        let standby = refusal(SINGLE, "Failover On\nFailover unit Secondary\nThis host: Secondary - Standby Ready\nOther host: Primary - Active\n").unwrap();
        assert!(
            standby.contains("standby") && standby.contains("active unit"),
            "{standby}"
        );
        assert!(
            refusal(SINGLE, "Failover On\nThis host: Secondary - Sync Config\n")
                .unwrap()
                .contains("neither active nor standby")
        );
        assert!(refusal(SINGLE, "Failover On\n")
            .unwrap()
            .contains("not whether"));
        assert!(
            refusal(SINGLE, "ERROR: % Invalid input detected at '^' marker.\n")
                .unwrap()
                .contains("did not say")
        );
        assert!(
            refusal("Security context mode: multiple\n", "Failover Off\n")
                .unwrap()
                .contains("multiple-context")
        );
        assert!(refusal(
            "ERROR: % Invalid input detected at '^' marker.\n",
            "Failover Off\n"
        )
        .unwrap()
        .contains("did not say"));
        // The other unit's state is not this one's.
        assert!(refusal(
            SINGLE,
            "Failover On\nOther host: Primary - Active\nThis host: Secondary - Standby Ready\n"
        )
        .is_some());
    }
}
