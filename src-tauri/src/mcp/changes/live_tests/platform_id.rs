//! A device is driven only when its version text names a platform the
//! change pipeline has a procedure for. A text that merely holds "cisco"
//! or "ios" somewhere (IOS XR, a small-business switch, a `BIOS` line)
//! was taken for IOS, and was sent IOS's copy to flash and `configure
//! terminal`. IOS XR now has a procedure of its own, and is driven with
//! that one.

use super::*;

struct Proposed {
    outcome: corelens_mcp::Outcome,
    asked: Vec<String>,
    shown: usize,
    before: Vec<String>,
    lab: Lab,
}

/// A proposal approved as soon as it is shown, to an IOS fake that
/// answers `show version` with `banner`: what it ended with, every line
/// the device was asked, how many proposals were put to the engineer, and
/// the configuration from before.
async fn propose_against(banner: &str) -> Proposed {
    let lab = lab().await;
    lab.dev.answer("show version", banner);
    let before = lab.dev.running();
    let outcome = tokio::time::timeout(
        Duration::from_secs(60),
        approving_whatever_is_shown(&lab, description_on_spare()),
    )
    .await
    .expect("the call ends");
    let asked = lab.dev.asked();
    let shown = lab.shown.lock().unwrap().len();
    Proposed {
        outcome,
        asked,
        shown,
        before,
        lab,
    }
}

fn assert_refused_untouched(banner: &str, names: &str, p: &Proposed) {
    let Proposed {
        outcome,
        asked,
        shown,
        before,
        lab,
    } = p;
    assert!(
        outcome.is_error,
        "{banner:?} was not refused: {}",
        outcome.text
    );
    assert!(
        outcome.text.contains(names),
        "the refusal names {names:?}: {}",
        outcome.text
    );
    assert!(
        outcome.text.contains("Cisco IOS / IOS-XE") && outcome.text.contains("Junos"),
        "the refusal lists what is supported: {}",
        outcome.text
    );
    assert!(
        !asked.iter().any(|a| a == "show running-config"),
        "{banner:?}: the configuration was read: {asked:?}"
    );
    assert!(
        !asked.iter().any(|a| a.starts_with("configure")
            || a.starts_with("copy ")
            || a.contains("LAB-PORT")),
        "{banner:?}: {asked:?}"
    );
    assert_eq!(*shown, 0, "nothing was put to the engineer");
    assert_eq!(&lab.dev.running(), before);
}

// The IOS fake answering with XR's banner is driven as XR: never with
// IOS's copy to flash or `configure terminal`. It does not answer XR's
// reads, so nothing is written to it at all.
#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_is_driven_with_the_xr_procedure_never_with_ios_s() {
    let banner = "Cisco IOS XR Software, Version 7.5.2\r\nCopyright (c) 2013-2022 by Cisco Systems, Inc.\r\n\r\nBuild Information:\r\n Built By     : fixture\r\n";
    let Proposed {
        outcome,
        asked,
        shown,
        before,
        lab,
    } = propose_against(banner).await;
    assert!(shown > 0, "proposed as XR: {}", outcome.text);
    let c = lab.shown.lock().unwrap()[0].clone();
    assert_eq!(c.targets[0].platform, Platform::CiscoIosXr);
    let asked = past_the_trial(&asked, &c);
    assert!(
        !asked.iter().any(|a| a.starts_with("configure")
            || a.starts_with("copy ")
            || a.contains("LAB-PORT")),
        "{asked:?}"
    );
    assert!(
        asked.iter().any(|a| a == "show configuration sessions"),
        "XR's own read: {asked:?}"
    );
    assert_eq!(lab.dev.running(), before);
}

// The small-business banner is reconstructed from Cisco's documentation of
// the CBS350's `show version`, not captured from a switch.
#[tokio::test(flavor = "multi_thread")]
async fn a_cisco_small_business_switch_is_refused_at_proposal_and_nothing_is_read_or_sent() {
    let banner = "Active-image: flash://system/images/image_cbs_ros_3.1.1.7_release_cisco_signed.bin\r\n  Version: 3.1.1.7\r\n  MD5 Digest: 00000000000000000000000000000000\r\n  Date: 01-Jan-2026\r\n  Time: 00:00:00\r\n";
    assert_refused_untouched(banner, "small-business", &propose_against(banner).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_text_that_only_says_bios_is_refused_at_proposal_and_nothing_is_read_or_sent() {
    let banner = "Fixture Appliance OS 2.4\r\nBIOS version 1.0.7\r\nSerial FIXTURE0001\r\n";
    assert_refused_untouched(banner, "not recognised", &propose_against(banner).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn threat_defense_is_refused_and_told_to_be_changed_from_its_management_center() {
    let banner = "-------------------[ FTD-1 ]--------------------\r\nModel                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)\r\n";
    assert_refused_untouched(banner, "management center", &propose_against(banner).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ios_xe_banner_is_still_driven_as_ios() {
    let banner = "Cisco IOS XE Software, Version 17.09.04a\r\nCisco IOS Software [Cupertino], C9800 Software (C9800_IOSXE-K9), Version 17.9.4a, RELEASE SOFTWARE (fc3)\r\nWLC1 uptime is 2 weeks\r\n";
    let Proposed {
        outcome,
        asked,
        shown,
        lab,
        ..
    } = propose_against(banner).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    assert!(shown > 0, "the proposal was put to the engineer");
    assert!(asked.iter().any(|a| a == "configure terminal"), "{asked:?}");
    assert!(lab.running_text().contains("description LAB-PORT"));
}
