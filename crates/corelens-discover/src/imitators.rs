//! Platforms read with the Cisco commands most others imitate, and which
//! say what they are in words of their own: a Cisco small business switch,
//! ExtremeXOS, FastIron on a Ruckus ICX, and a Viptela router.
//!
//! Their version replies name no model a Cisco banner would, and two of
//! them no model at all, so each has the command that does, with the
//! reading of its model and its serial. The kind of box follows from the
//! system: each of these runs on one.
//!
//! **Built from the vendors' command references and ntc-templates' captures
//! of the small business and FastIron replies, not from a device met here.**

use crate::dialect::Identity;
use crate::types::DeviceClass;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Imitator {
    SmallBusiness,
    ExtremeXos,
    FastIron,
    /// A vEdge answers `show version` with its release and not a word
    /// more, so this is what such a reply may be until `show system
    /// status` has said so.
    Viptela,
}

/// The value beside a label that ends in a colon, the first that has one.
fn beside<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    text.lines().find_map(|l| {
        let (key, value) = l.split_once(':')?;
        (key.trim().eq_ignore_ascii_case(label) && !value.trim().is_empty()).then(|| value.trim())
    })
}

impl Imitator {
    /// Which of them a version text is, or none.
    pub fn of(version: &str) -> Option<Imitator> {
        let lower = crate::dialect::without_own_name(version);
        let starts = |label: &str| lower.lines().any(|l| l.trim_start().starts_with(label));
        // Three version lines, the software's, the boot code's and the
        // hardware's, and no product's name.
        if starts("sw version ") && starts("boot version ") && starts("hw version ") {
            Some(Imitator::SmallBusiness)
        } else if lower.contains("extremexos") {
            Some(Imitator::ExtremeXos)
        } else if lower.contains("fastiron") || lower.contains("icx") {
            Some(Imitator::FastIron)
        } else if lower.contains("viptela") || crate::release::is_only_a_release(version) {
            Some(Imitator::Viptela)
        } else {
            None
        }
    }

    /// The commands its model and serial are in, beyond the version.
    pub fn identity_commands(self) -> &'static [&'static str] {
        match self {
            Imitator::SmallBusiness => &["show system", "show system id"],
            Imitator::ExtremeXos => &["show switch"],
            Imitator::FastIron => &[],
            Imitator::Viptela => &["show system status"],
        }
    }

    pub fn identity(self, version: &str, extra: &[String]) -> Identity {
        let reply = |n: usize| extra.get(n).map(String::as_str).unwrap_or("");
        let one = |s: Option<&str>| s.map(str::to_string).into_iter().collect::<Vec<_>>();
        match self {
            // `System Description: SG300-28 28-Port Gigabit Managed Switch`.
            Imitator::SmallBusiness => Identity {
                model: beside(reply(0), "System Description").and_then(crate::model::model_named),
                serials: one(beside(reply(1), "Serial number")),
                class: Some(DeviceClass::Switch),
                ..Identity::default()
            },
            Imitator::ExtremeXos => Identity {
                model: beside(reply(0), "System Type").map(str::to_string),
                serials: exos_serial(version).into_iter().collect(),
                class: Some(DeviceClass::Switch),
                ..Identity::default()
            },
            Imitator::FastIron => {
                let (model, serials) = fastiron(version);
                Identity {
                    model,
                    serials,
                    class: Some(DeviceClass::Switch),
                    ..Identity::default()
                }
            }
            Imitator::Viptela => {
                let status = reply(0);
                if !format!("{version}\n{status}")
                    .to_ascii_lowercase()
                    .contains("viptela")
                {
                    return Identity::default();
                }
                Identity {
                    model: beside(status, "Model name").map(str::to_string),
                    serials: one(beside(status, "Chassis serial number")),
                    class: Some(DeviceClass::Router),
                    ..Identity::default()
                }
            }
        }
    }
}

/// `Switch      : 800616-00-05 1629N-41573 Rev 5.0 BootROM: 2.0.1.7`: the
/// serial number after the part number.
pub fn exos_serial(version: &str) -> Option<String> {
    let words = beside(version, "Switch")?;
    let mut words = words.split_whitespace();
    let part = words.next()?;
    words
        .next()
        .filter(|s| part.contains('-') && *s != "Rev")
        .map(str::to_string)
}

/// `UNIT 1: SL 1: ICX7150-24P POE 24-port Management Module`, and under it
/// `Serial  #: …`: the first unit's model, and every unit's serial.
fn fastiron(version: &str) -> (Option<String>, Vec<String>) {
    let mut model = None;
    let mut serials: Vec<String> = Vec::new();
    for line in version.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["UNIT", _, "SL", "1:", name, ..] if model.is_none() => {
                model = Some(name.to_string());
            }
            ["Serial", "#:", serial, ..] if !serials.iter().any(|s| s == serial) => {
                serials.push(serial.to_string());
            }
            _ => {}
        }
    }
    (model, serials)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FASTIRON: &str = include_str!("../../../resources/templates/tests/brocade_fastiron/show_version/brocade_fastiron_show_version.raw");
    const SMALL: &str = "SW version    1.4.8.6 ( date  06-Jun-2017 time  11:37:32 )\nBoot version    1.3.5.06 ( date  21-Jul-2013 time  15:12:10 )\nHW version    V03\n";

    #[test]
    fn each_names_its_model_and_its_serial_where_it_keeps_them() {
        let of = |version: &str, extra: &[&str]| {
            let kind = Imitator::of(version).unwrap();
            assert!(kind.identity_commands().len() >= extra.len());
            let extra: Vec<String> = extra.iter().map(|s| s.to_string()).collect();
            let id = kind.identity(version, &extra);
            (id.model, id.serials, id.class)
        };
        assert_eq!(
            of(
                SMALL,
                &[
                    "System Description:                       SG300-28 28-Port Gigabit Managed Switch\nSystem Name:   SW-1\n",
                    "Serial number : FAKE000001\n"
                ]
            ),
            (
                Some("SG300-28".into()),
                vec!["FAKE000001".into()],
                Some(DeviceClass::Switch)
            )
        );
        // One whose description names no model has none.
        assert_eq!(
            of(
                SMALL,
                &["System Description:   24-Port 10/100 PoE Managed Switch\n"]
            )
            .0,
            None
        );
        assert_eq!(
            of(
                "Switch      : 800616-00-05 FAKE000002 Rev 5.0 BootROM: 2.0.1.7    IMG: 31.7.1.4\nImage   : ExtremeXOS version 31.7.1.4 by release-manager\n",
                &["SysName:          SW-2\nSystem Type:      X440G2-24p-10G4\n"]
            ),
            (
                Some("X440G2-24p-10G4".into()),
                vec!["FAKE000002".into()],
                Some(DeviceClass::Switch)
            )
        );
        let (model, serials, class) = of(FASTIRON, &[]);
        assert_eq!(model.as_deref(), Some("ICX6450-48P"));
        assert_eq!(serials.len(), 6, "one for each unit: {serials:?}");
        assert_eq!(class, Some(DeviceClass::Switch));
    }

    /// A reply that is a release alone is a vEdge's only once the system's
    /// own status says Viptela.
    #[test]
    fn a_bare_release_is_a_vedge_only_where_its_status_says_so() {
        let kind = Imitator::of("20.6.4\n").unwrap();
        assert_eq!(kind, Imitator::Viptela);
        let status = "Viptela (tm) vedge Operating System Software\nVersion: 20.6.4\nModel name:              vedge-2000\nChassis serial number:   FAKE000003\n";
        let id = kind.identity("20.6.4\n", &[status.to_string()]);
        assert_eq!(id.model.as_deref(), Some("vedge-2000"));
        assert_eq!(id.serials, ["FAKE000003"]);
        assert_eq!(id.class, Some(DeviceClass::Router));
        assert_eq!(
            kind.identity("20.6.4\n", &["% Invalid input detected".to_string()]),
            Identity::default()
        );
        assert_eq!(Imitator::of("Cisco IOS Software, Version 15.2(7)E3"), None);
    }
}
