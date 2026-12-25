//! The release a device runs, as the one word a person compares: `17.9.4a`,
//! `FL.10.13.1040`, `10.3(4a)`.
//!
//! A version reply is a page of text and every platform puts its release
//! somewhere else in it: after `Version` on a banner line, beside a label
//! of its own, or alone on a line under an image stamp. [`release_in`]
//! finds it; where a reply names none it says so, and nothing is shown.
//! The first line of the reply is never the release: on one platform it is
//! the date, on another a rule of dashes, on a third an image's path.
//!
//! Both engines write a release through [`normalised`], so the same device
//! read by either says the same words and a run with the other engine
//! finds no change in it.
//!
//! The shapes here are the replies the crawler's dialects and the
//! catalogs' templates already read; each is in the tests below. A reply
//! reconstructed from documentation is said to be in its own module.

/// The release named in a version reply, or `None` where it names none.
pub fn release_in(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    banner_release(&lines)
        .or_else(|| labelled_release(&lines))
        .or_else(|| under_an_image_stamp(&lines))
        .or_else(|| any_version_word(&lines))
        .or_else(|| the_whole_reply(&lines))
        .and_then(|found| normalised(&found))
}

/// The one form a release is written in, whichever engine read it: its
/// spaces single, a note after it in brackets or parentheses left out
/// (`10.3(4a) [Maintenance Release]`, `7.14.3 (stable)`), a word in
/// capitals after a release that starts as a number left out (`7.9.2 LNT`,
/// IOS XR saying what it runs over), and a `v` in front of its number left
/// out (`v2.0.9-hotfix.7`). `None` where nothing is left.
pub fn normalised(release: &str) -> Option<String> {
    let mut words: Vec<&str> = release.split_whitespace().collect();
    // A note is a last word, or last words, wholly in brackets.
    while words.len() > 1 {
        let closes = match words.last().and_then(|w| w.chars().last()) {
            Some(')') => '(',
            Some(']') => '[',
            _ => break,
        };
        let Some(opens_at) = words.iter().rposition(|w| w.starts_with(closes)) else {
            break;
        };
        if opens_at == 0 {
            break;
        }
        words.truncate(opens_at);
    }
    // A word with no number in it says nothing of which release this is.
    // Only in capitals, and only after a number: `Release` in `7.1.070
    // Release 3612` is followed by the part that tells two builds apart.
    if words.first().is_some_and(|w| starts_as_a_number(w)) {
        while words.len() > 1
            && words
                .last()
                .is_some_and(|w| w.chars().all(|c| c.is_ascii_uppercase()))
        {
            words.pop();
        }
    }
    let mut out = words.join(" ");
    let mut chars = out.chars();
    if chars.next() == Some('v') && chars.next().is_some_and(|c| c.is_ascii_digit()) {
        out.remove(0);
    }
    (!out.is_empty()).then_some(out)
}

/// The word after `marker` in `line`, where there is one, without the
/// comma or bracketed note that follows it (`17.9.4a,`, `6.5.3[Default]`).
fn word_after(line: &str, marker: &str) -> Option<String> {
    let at = find_ignoring_case(line, marker)?;
    let word = line[at + marker.len()..]
        .trim_start_matches([':', ' ', '\t'])
        .split_whitespace()
        .next()?;
    let word = word.trim_end_matches([',', ';']);
    let word = match word.find('[') {
        Some(note) if note > 0 && word.ends_with(']') => &word[..note],
        _ => word,
    };
    names_a_release(word).then(|| word.to_string())
}

fn find_ignoring_case(line: &str, marker: &str) -> Option<usize> {
    line.to_ascii_lowercase().find(&marker.to_ascii_lowercase())
}

/// Whether a word could be a release: it has a digit in it and is not a
/// date or a size.
fn names_a_release(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit()) && !word.contains('/')
}

/// The release on a banner line that names the software and then says
/// `Version`.
///
/// IOS XE prints two: `Cisco IOS XE Software, Version 17.09.04a`, and
/// under it the IOS line, `Cisco IOS Software [Cupertino], …, Version
/// 17.9.4a, RELEASE SOFTWARE`. The IOS line is the one read, on IOS and
/// IOS XE alike: it is the form the device writes everywhere else.
fn banner_release(lines: &[&str]) -> Option<String> {
    let said_by = |names: &[&str]| {
        lines.iter().find_map(|l| {
            let lower = l.to_ascii_lowercase();
            names
                .iter()
                .any(|n| lower.contains(n))
                .then(|| word_after(l, "version"))
                .flatten()
        })
    };
    // A Threat Defense image names its own release on its model line
    // (`Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build
    // 172)`); the `Adaptive Security Appliance Software Version` under it
    // is the release of the ASA engine inside it.
    said_by(&["threat defense"])
        .or_else(|| said_by(&["cisco ios software", "ios (tm)"]))
        .or_else(|| {
            said_by(&[
                "cisco ios xe software",
                "cisco ios xr software",
                "cisco ios-xe software",
                "cisco ios-xr software",
                "cisco adaptive security appliance software",
            ])
        })
        .or_else(|| comware(lines))
        .or_else(|| vrp(lines))
}

/// `HPE Comware Software, Version 7.1.070, Release 3612`: the platform's
/// version and the release of this build, which is the part that changes
/// between two images of one version.
fn comware(lines: &[&str]) -> Option<String> {
    let line = lines
        .iter()
        .find(|l| find_ignoring_case(l, "comware software").is_some())?;
    let version = word_after(line, "version")?;
    Some(match word_after(line, "release") {
        Some(release) => format!("{version} Release {release}"),
        None => version,
    })
}

/// `VRP (R) software, Version 5.170 (S6730 V200R021C10SPC600)`: the words
/// in the parentheses are the release of the product; the number before
/// them is the platform's and is the same on every model.
fn vrp(lines: &[&str]) -> Option<String> {
    let line = lines
        .iter()
        .find(|l| find_ignoring_case(l, "vrp (r) software").is_some())?;
    let inside = line.rsplit_once('(')?.1.trim_end().strip_suffix(')')?;
    (!inside.trim().is_empty()).then(|| inside.trim().to_string())
}

/// How a label's value follows it.
#[derive(Clone, Copy, PartialEq)]
enum After {
    /// A colon, with or without spaces before it.
    Colon,
    /// A run of dots that leads to it.
    Dots,
    /// Spaces alone.
    Space,
}

/// The labels a platform writes its release beside, each with the
/// platform that writes it, most particular first. A label is the whole
/// of what stands before the value, from the start of the line.
const LABELS: &[(&str, After)] = &[
    // NX-OS: ` NXOS: version 10.3(4a) [Maintenance Release]`, and before
    // release 7, `system:    version 6.0(2)U6(10)`.
    ("nxos: version", After::Space),
    ("system: version", After::Space),
    // PAN-OS, `show system info`.
    ("sw-version", After::Colon),
    // EOS.
    ("software image version", After::Colon),
    // Junos.
    ("junos", After::Colon),
    // OS10.
    ("os version", After::Colon),
    // Onyx: `Product release:   3.10.4504`.
    ("product release", After::Colon),
    // SONiC: `SONiC Software Version: SONiC.202311.0`.
    ("sonic software version", After::Colon),
    // AireOS, `show sysinfo`: `Product Version........ 8.10.185.0`.
    ("product version", After::Dots),
    // Gaia, `show version all`: `Product version Check Point Gaia R81.10`.
    // Written from Check Point's documentation, as the Gaia reader is.
    ("product version check point gaia", After::Space),
    // FastIron: `SW: Version 08.0.95hT211`.
    ("sw: version", After::Space),
    // Cisco Small Business: `SW version    1.4.8.6 ( date … )`.
    ("sw version", After::Space),
    // ArubaOS-Switch, `show system`.
    ("software revision", After::Colon),
    // Cumulus 4, `net show system`: `Build............ Cumulus Linux 4.4.0`.
    ("build", After::Dots),
    // ExtremeXOS: `Image   : ExtremeXOS version 31.7.1.4 by release-manager`.
    ("image : extremexos version", After::Space),
    // AOS-CX, EdgeOS, VyOS, RouterOS and IOS XR's build information: the
    // one word, and nothing before it.
    ("version", After::Colon),
];

/// The release beside one of [`LABELS`].
fn labelled_release(lines: &[&str]) -> Option<String> {
    LABELS.iter().find_map(|(label, after)| {
        lines.iter().find_map(|line| {
            let value = value_beside(line, label, *after)?;
            release_of_value(value)
        })
    })
}

/// What stands beside `label` on `line`, where the line starts with that
/// label and the value follows it as `after` says. The label's words are
/// compared whatever their case and however many spaces part them.
fn value_beside<'a>(line: &'a str, label: &str, after: After) -> Option<&'a str> {
    let mut rest = line;
    for (i, word) in label.split(' ').enumerate() {
        if i > 0 {
            rest = rest.trim_start_matches([' ', '\t']);
        }
        if rest.len() < word.len() || !rest.is_char_boundary(word.len()) {
            return None;
        }
        let (head, tail) = rest.split_at(word.len());
        if !head.eq_ignore_ascii_case(word) {
            return None;
        }
        rest = tail;
    }
    let value = match after {
        After::Colon => rest.trim_start_matches([' ', '\t']).strip_prefix(':')?,
        After::Dots => {
            let led = rest.trim_start_matches('.');
            if rest.len() - led.len() < 2 {
                return None;
            }
            led
        }
        After::Space => {
            if !rest.starts_with([' ', '\t']) {
                return None;
            }
            rest
        }
    };
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}

/// The release in a label's value, or in a platform's own account of what
/// it runs. It is the first word that starts as a number does: a product's
/// name may stand before it (`Cumulus Linux 4.4.0`, `FortiGate-100F
/// v7.4.7,build2731`) and a date, a build or a note after it (`1.4.8.6 (
/// date 06-Jun-2017 … )`). Where no word starts so, a value of one word
/// with a number in it is the release (`FL.10.13.1040`). What stands
/// beyond a gap is another column and is not read.
fn release_of_value(value: &str) -> Option<String> {
    let value = value.trim();
    let column = value.split("  ").next().unwrap_or(value);
    let mut words = column.split_whitespace();
    let first = words.next()?;
    let word = if starts_as_a_number(first) {
        first
    } else {
        match words.find(|w| starts_as_a_number(w)) {
            Some(later) => later,
            None => first,
        }
    };
    // A build follows a comma (`v7.4.7,build2731,250203`).
    let word = word.split(',').next().unwrap_or(word).trim_end_matches(';');
    // SONiC names itself in front of its own release.
    let word = word.strip_prefix("SONiC.").unwrap_or(word);
    names_a_release(word).then(|| word.to_string())
}

/// The release in a platform's own words for what it runs (`FortiGate-100F
/// v7.4.7,build2731,250203 (GA.M)`, `Cumulus Linux 5.9.1`), in the one
/// form; `None` where the words name none.
pub fn release_named(words: &str) -> Option<String> {
    release_of_value(words).and_then(|found| normalised(&found))
}

fn starts_as_a_number(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if c.is_ascii_digit() => true,
        Some('v') => chars.next().is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// ArubaOS-Switch's `show version` is an image stamp: the path the image
/// was built at, and under it the date, the release and a build number,
/// each alone on its line. The release is the line shaped as one:
/// letters, then numbers, dots between (`WC.16.11.0021`).
fn under_an_image_stamp(lines: &[&str]) -> Option<String> {
    let at = lines
        .iter()
        .position(|l| l.to_ascii_lowercase().starts_with("image stamp"))?;
    lines[at + 1..]
        .iter()
        .take(4)
        .find(|l| {
            let mut parts = l.split('.');
            let letters = parts
                .next()
                .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphabetic()));
            let numbers: Vec<&str> = parts.collect();
            letters
                && numbers.len() >= 2
                && numbers
                    .iter()
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()))
        })
        .map(|l| l.to_string())
}

/// Parts of a device whose own version is not the release it runs.
const NOT_THE_SOFTWARE: &[&str] = &[
    "bios",
    "boot",
    "rom",
    "hardware",
    "hw ",
    "kernel",
    "licen",
    "gpl",
    "loader",
    "cpld",
    "fpga",
    "pcb",
    "firmware",
    "build",
    "format",
    "vdb",
    "lsp",
    "dictionary",
    "package",
];

/// Where no platform's own shape was found: the first `version` in the
/// reply followed by a word that starts as a number does, on a line that
/// is not about a part of the device.
fn any_version_word(lines: &[&str]) -> Option<String> {
    lines.iter().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        let at = lower.find("version")?;
        if NOT_THE_SOFTWARE.iter().any(|w| lower[..at].contains(w)) {
            return None;
        }
        word_after(line, "version").filter(|w| starts_as_a_number(w))
    })
}

/// Whether a version reply is a release and not a word more.
pub fn is_only_a_release(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    the_whole_reply(&lines).is_some()
}

/// A reply that is the release and nothing else, as a vEdge answers `show
/// version`: one line, one word, numbers with dots between.
fn the_whole_reply(lines: &[&str]) -> Option<String> {
    let mut said = lines.iter().filter(|l| !l.is_empty());
    let (only, None) = (said.next()?, said.next()) else {
        return None;
    };
    let parts: Vec<&str> = only.split('.').collect();
    let number = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric());
    (starts_as_a_number(only) && parts.len() >= 2 && parts.iter().all(number))
        .then(|| only.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ios_and_ios_xe_say_the_release_of_the_ios_line() {
        let xe = "\
Cisco IOS XE Software, Version 17.09.04a
Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_IOSXE), Version 17.9.4a, RELEASE SOFTWARE (fc3)
Technical Support: http://www.cisco.com/techsupport
ROM: IOS-XE ROMMON
BOOTLDR: System Bootstrap, Version 17.9.1r, RELEASE SOFTWARE (P)
";
        assert_eq!(release_in(xe).as_deref(), Some("17.9.4a"));
        let ios = "\
Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E3, RELEASE SOFTWARE (fc3)
ROM: Bootstrap program is C2960X boot loader
BOOTLDR: C2960X Boot Loader (C2960X-HBOOT-M) Version 15.2(6r)E, RELEASE SOFTWARE (fc1)
";
        assert_eq!(release_in(ios).as_deref(), Some("15.2(7)E3"));
        // An IOS XE that prints its own line alone.
        assert_eq!(
            release_in("Cisco IOS XE Software, Version 16.12.04\n").as_deref(),
            Some("16.12.04")
        );
    }

    #[test]
    fn a_reply_that_is_the_release_alone_is_the_release() {
        assert_eq!(release_in("20.6.4\n").as_deref(), Some("20.6.4"));
        assert_eq!(release_in("192 packets sent\n"), None);
        assert_eq!(release_in("20.6.4\n25\n"), None);
    }

    #[test]
    fn ios_xr_is_read_past_the_date_it_prints_first() {
        let xr = "\
Thu Dec  4 10:15:22.481 UTC

Cisco IOS XR Software, Version 7.9.2
Copyright (c) 2013-2023 by Cisco Systems, Inc.

Build Information:
 Built By     : builder
 Version      : 7.9.2
";
        assert_eq!(release_in(xr).as_deref(), Some("7.9.2"));
        assert_eq!(
            release_in("Cisco IOS XR Software, Version 6.5.3[Default]\n").as_deref(),
            Some("6.5.3")
        );
        // IOS XR 7 on the platforms that run it over Linux says so after
        // the release; the word is no part of it.
        let lnt = "\
Tue Jan 16 13:19:27.208 AEST
Cisco IOS XR Software, Version 7.9.2 LNT
Copyright (c) 2013-2023 by Cisco Systems, Inc.

Build Information:
 Built By     : builder
 Version      : 7.9.2
 Label        : 7.9.2
";
        assert_eq!(release_in(lnt).as_deref(), Some("7.9.2"));
    }

    #[test]
    fn aos_cx_is_read_past_its_rule_of_dashes() {
        let cx = "\
-----------------------------------------------------------------------------
ArubaOS-CX
(c) Copyright 2017-2025 Hewlett Packard Enterprise Development LP
-----------------------------------------------------------------------------
Version      : FL.10.13.1040
Build Date   : 2025-03-04 18:20:11 UTC
Build ID     : ArubaOS-CX:FL.10.13.1040:0a1b2c3d4e5f:202503041745
Service OS Version : FL.01.14.0003
BIOS Version       : FL.01.0003
";
        assert_eq!(release_in(cx).as_deref(), Some("FL.10.13.1040"));
    }

    #[test]
    fn arubaos_switch_is_the_release_under_its_image_stamp() {
        let stamp = "\
Image stamp:    /ws/swbuildm/rel_example/code/build/lvm(swbuildm_rel_example)
                Mar 10 2025 10:26:52
                WC.16.11.0021
                3055
Boot Image:     Primary

Boot ROM Version:    WC.16.01.0010
Active Boot ROM:     Primary
";
        assert_eq!(release_in(stamp).as_deref(), Some("WC.16.11.0021"));
        // And `show system` says it beside a label.
        let system = "  Software revision  : WC.16.11.0021        Base MAC Addr      : 02aa61-000401\n  ROM Version        : WC.16.01.0010        Serial Number      : CN00FAKE04\n";
        assert_eq!(release_in(system).as_deref(), Some("WC.16.11.0021"));
    }

    #[test]
    fn a_small_business_switch_is_its_sw_version_without_the_date() {
        let sg = "\
SW version    1.4.8.6 ( date  06-Jun-2017 time  11:37:32 )
Boot version    1.3.5.06 ( date  21-Jul-2013 time  15:12:10 )
HW version    V03
";
        assert_eq!(release_in(sg).as_deref(), Some("1.4.8.6"));
    }

    #[test]
    fn each_platform_s_own_label_is_read() {
        for (reply, release) in [
            (
                "Cisco Nexus Operating System (NX-OS) Software\nthe GNU General Public License (GPL) version 2.0 or\nSoftware\n  BIOS: version 05.47\n NXOS: version 10.3(4a) [Maintenance Release]\n  Host NXOS: version 10.3(4a)\n",
                "10.3(4a)",
            ),
            (
                "Cisco Nexus Operating System (NX-OS) Software\nSoftware\n  BIOS:      version 3.6.0\n  kickstart: version 6.0(2)U6(10)\n  system:    version 6.0(2)U6(10)\n",
                "6.0(2)U6(10)",
            ),
            (
                "Cisco Adaptive Security Appliance Software Version 9.16(4)57\nSSP Operating System Version 2.10(1.217)\nDevice Manager Version 7.18(1)152\n",
                "9.16(4)57",
            ),
            (
                // A Threat Defense image: its own release, on its model
                // line, and not that of the ASA engine inside it.
                "-------------------[ FW-EDGE ]--------------------\nModel                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)\nLSP version               : lsp-rel-20240916-1510\n----------------------------------------------------\n\nCisco Adaptive Security Appliance Software Version 9.20(2)2\n",
                "7.4.1",
            ),
            (
                "--------------[ fw-virtual.example.net ]---------------\nModel                     : Cisco Firepower Threat Defense for VMware (75) Version 7.2.5 (Build 208)\nUUID                      : 00000000-0000-4000-8000-000000000075\n----------------------------------------------------\n\nCisco Adaptive Security Appliance Software Version 9.18(3)53\n",
                "7.2.5",
            ),
            (
                // Reconstructed from Check Point's documentation, as the
                // Gaia reader's own fixture is.
                "Product version Check Point Gaia R81.10\nOS build 335\nOS kernel version 3.10.0-957.21.3cpx86_64\nOS edition 64-bit\n",
                "R81.10",
            ),
            (
                "hostname: PA-EDGE\nmodel: PA-3220\nsw-version: 11.1.4-h7\nglobal-protect-client-package-version: 0.0.0\napp-version: 8912-9134\n",
                "11.1.4-h7",
            ),
            (
                "fpc0:\n--------------------------------------------------------------------------\nHostname: ACC-J1\nModel: ex2300-48p\nJunos: 21.4R3-S5.4\nJUNOS OS Kernel 64-bit  [20230808.0f4d4cc_builder_stable_12_214]\n",
                "21.4R3-S5.4",
            ),
            (
                "Arista DCS-7050SX3-48YC8-F\nHardware version: 11.10\nSoftware image version: 4.30.4M\nInternal build version: 4.30.4M-33963431.4304M\n",
                "4.30.4M",
            ),
            (
                "Dell EMC Networking OS10 Enterprise\nCopyright (c) 1999-2023 by Dell Inc. All Rights Reserved.\nOS Version: 10.5.5.0\nBuild Version: 10.5.5.0.98\n",
                "10.5.5.0",
            ),
            (
                "\nSONiC Software Version: SONiC.202311.0-example\nSONiC OS Version: 12\nKernel: 6.1.0-11-2-amd64\n",
                "202311.0-example",
            ),
            (
                "Product Name..................................... Cisco Controller\nProduct Version.................................. 8.10.185.0\nBootloader Version............................... 8.5.103.0\n",
                "8.10.185.0",
            ),
            (
                "  Copyright (c) Ruckus Networks, Inc. All rights reserved.\n    UNIT 1: compiled on Mar  4 2024 at 07:12:40 labeled as SPR08095h\n        SW: Version 08.0.95hT211\n  Boot-Monitor Image size = 786944, Version:10.1.26T215 (mnz10126)\n",
                "08.0.95hT211",
            ),
            (
                "Hostname......... leaf1\nBuild............ Cumulus Linux 4.4.0\nUptime........... 3 days, 4:02:10\n",
                "4.4.0",
            ),
            (
                "Switch      : 800616-00-05 FAKE62050001 Rev 5.0 BootROM: 2.0.1.7    IMG: 31.7.1.4\n\nImage   : ExtremeXOS version 31.7.1.4 by release-manager\n          on Wed Jan 10 07:22:05 EST 2024\nBootROM : Default 2.0.1.7     Alternate 2.0.1.7\n",
                "31.7.1.4",
            ),
            (
                "Version:      v2.0.9-hotfix.7\nBuild ID:     5000001\nHW model:     EdgeRouter 4\n",
                "2.0.9-hotfix.7",
            ),
            (
                "Version:          VyOS 1.4.0 (example)\nRelease train:    sagitta\n",
                "1.4.0",
            ),
            (
                "                   uptime: 3w2d4h17m9s\n                  version: 7.14.3 (stable)\n         factory-software: 7.1\n",
                "7.14.3",
            ),
            (
                "HPE Comware Software, Version 7.1.070, Release 3612\nCopyright (c) 2010-2024 Hewlett Packard Enterprise Development LP\nBoot image version: 7.1.070, Release 3612\n",
                "7.1.070 Release 3612",
            ),
            (
                "Huawei Versatile Routing Platform Software\nVRP (R) software, Version 5.170 (S6730 V200R021C10SPC600)\nCopyright (C) 2000-2024 HUAWEI TECH Co., Ltd.\n",
                "S6730 V200R021C10SPC600",
            ),
            (
                "Aruba Operating System Software.\nArubaOS (MODEL: 7030), Version 8.10.0.10\nROM: System Bootstrap, Version CPBoot 1.2.1.0 (build 72911)\n",
                "8.10.0.10",
            ),
        ] {
            assert_eq!(release_in(reply).as_deref(), Some(release), "{reply}");
        }
    }

    #[test]
    fn a_platform_s_own_words_for_what_it_runs_come_to_the_release() {
        for (words, release) in [
            ("FortiGate-100F v7.4.7,build2731,250203 (GA.M)", "7.4.7"),
            (
                "FortiSwitch-248E-FPOE v7.4.4,build0868,240802 (GA)",
                "7.4.4",
            ),
            ("Cumulus Linux 5.9.1 (example)", "5.9.1"),
            ("WC.16.11.0021", "WC.16.11.0021"),
            ("6.6.65.15239", "6.6.65.15239"),
        ] {
            assert_eq!(release_named(words).as_deref(), Some(release), "{words}");
        }
        // A product's name alone is no release.
        assert_eq!(release_named("Cumulus Linux"), None);
        assert_eq!(release_named(""), None);
    }

    #[test]
    fn a_reply_that_names_no_release_gives_none_and_never_its_first_line() {
        for reply in [
            "",
            "Thu Dec  4 10:15:22.481 UTC\n",
            "-----------------------------------------------------------------------------\nSomething OS\n",
            "Image stamp:    /ws/build/path(build)\n",
            "  Copyright (c) Example Networks, Inc. All rights reserved.\n",
            "          operational                    applied  pending  description\n--------  -----------------------------  -------  -------  ----------\n",
            "BIOS: version 05.47\nBoot version 1.3.5.06\nHardware version: 11.10\n",
            "% Invalid input detected at '^' marker.\n",
        ] {
            assert_eq!(release_in(reply), None, "{reply:?}");
        }
    }

    #[test]
    fn a_release_is_written_one_way_by_whoever_read_it() {
        for (read, written) in [
            ("17.9.4a", "17.9.4a"),
            ("  17.9.4a  ", "17.9.4a"),
            ("10.3(4a) [Maintenance Release]", "10.3(4a)"),
            ("10.3(4a)", "10.3(4a)"),
            ("7.14.3 (stable)", "7.14.3"),
            ("v2.0.9-hotfix.7", "2.0.9-hotfix.7"),
            ("S6730  V200R021C10SPC600", "S6730 V200R021C10SPC600"),
            ("V200R021C10SPC600", "V200R021C10SPC600"),
            ("9.16(4)57", "9.16(4)57"),
            ("08.0.95hT211", "08.0.95hT211"),
            ("7.1.070 Release 3612", "7.1.070 Release 3612"),
            // What a template reads to the end of IOS XR's banner line.
            ("7.9.2 LNT", "7.9.2"),
            ("7.5.2 LNT [Default]", "7.5.2"),
            // A word in capitals is a note only after a release that
            // starts as a number does.
            ("R81.10", "R81.10"),
            ("FL.10.13.1040", "FL.10.13.1040"),
            ("WC.16.11.0021", "WC.16.11.0021"),
        ] {
            assert_eq!(normalised(read).as_deref(), Some(written), "{read:?}");
        }
        assert_eq!(normalised("   "), None);
        // A note alone is not cut to nothing.
        assert_eq!(normalised("(stable)").as_deref(), Some("(stable)"));
    }
}
