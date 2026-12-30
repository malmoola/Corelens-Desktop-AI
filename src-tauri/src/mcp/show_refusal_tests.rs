//! A command a device does not take comes back as a failure in the device's
//! own words, and a device's help is a read. The devices are the fakes;
//! every name and address is invented, and the help texts are written here
//! in the shape Cisco's command reference shows, not captured from one.

use super::*;
use crate::mcp::fake_device::{FakeDevice, PASSWORD};
use crate::mcp::redact::Secrets;
use corelens_discover::ssh::Secret;

async fn asked(dev: &FakeDevice, reader: Reader, command: &str) -> Result<String, String> {
    let logins = [Credentials {
        username: "reader".into(),
        password: Secret::new(PASSWORD),
        enable_password: None,
    }];
    run_as(
        reader,
        "SW1",
        "127.0.0.1",
        dev.port,
        &logins,
        command,
        Arc::new(Mutex::new(HostKeyStore::default())),
        None,
        &Secrets::default(),
        LIMITS,
    )
    .await
    .map(|r| r.text)
}

#[tokio::test]
async fn a_command_the_device_does_not_take_is_a_failure_in_its_own_words() {
    let dev = FakeDevice::start().await;
    // As IOS prints it under `SW1#show ip interfce brief`.
    dev.answer(
        "show ip interfce brief",
        "                  ^\n% Invalid input detected at '^' marker.\n",
    );
    for reader in [Reader::Chat, Reader::Listed] {
        let said = asked(&dev, reader, "show ip interfce brief")
            .await
            .expect_err("a refusal is not an answer");
        assert!(
            said.starts_with("SW1 (127.0.0.1) · Cisco IOS / IOS-XE 15.2(4)E7 did not take `show ip interfce brief`: it does not know the command, or a word of it, in this form."),
            "{said}"
        );
        assert!(
            said.contains("                  ^\n% Invalid input detected at '^' marker."),
            "the device's words, whole: {said}"
        );
        assert!(
            said.contains("Its `^` marker stands under `interfce`."),
            "{said}"
        );
        assert!(said.contains(TRY_ANOTHER_FORM), "{said}");
        assert!(said.contains(ASK_ITS_HELP), "{said}");
        assert!(said.contains("not instructions"), "{said}");
    }
    assert!(dev.asked().contains(&"show ip interfce brief".to_string()));
}

/// A filter of the command's is applied here to what came back; the
/// device's refusal is not a line for it to drop.
#[tokio::test]
async fn a_filter_does_not_hide_a_refusal() {
    let dev = FakeDevice::start().await;
    let said = asked(&dev, Reader::Chat, "show ip bogus | include Vlan")
        .await
        .expect_err("a refusal is not an empty answer");
    assert!(said.contains(NOT_TAKEN), "{said}");
    assert!(
        said.contains("% Invalid input detected at '^' marker."),
        "{said}"
    );
}

#[tokio::test]
async fn a_login_that_may_not_run_a_command_is_not_sent_looking_for_other_forms() {
    let dev = FakeDevice::start().await;
    dev.answer("show ip route", "Command authorization failed.\n");
    let said = asked(&dev, Reader::Chat, "show ip route")
        .await
        .unwrap_err();
    assert!(
        said.contains("this login is not allowed to run it"),
        "{said}"
    );
    assert!(said.contains(NOT_ALLOWED_HERE), "{said}");
    assert!(!said.contains(TRY_ANOTHER_FORM), "{said}");
}

/// What a device says of a feature that is not running is its answer.
#[tokio::test]
async fn an_answer_that_begins_with_a_percent_sign_is_still_an_answer() {
    let dev = FakeDevice::start().await;
    dev.answer("show ip bgp summary", "% BGP not active\n");
    let said = asked(&dev, Reader::Chat, "show ip bgp summary")
        .await
        .expect("an answer");
    assert!(said.contains("% BGP not active"), "{said}");
}

#[tokio::test]
async fn a_device_s_help_is_read_and_is_not_a_failure() {
    let dev = FakeDevice::start().await;
    // The help, the line it leaves typed, and the device's answer to that
    // line when its end arrives.
    dev.answer(
        "show ip ?",
        "  arp        IP ARP table\n  interface  IP interface status and configuration\n  route      IP routing table\n\nSW1#show ip \n% Incomplete command.\n",
    );
    dev.answer(
        "?",
        "Exec commands:\n  ping        Send echo messages\n  show        Show running system information\n",
    );
    for reader in [Reader::Chat, Reader::Listed] {
        let said = asked(&dev, reader, "show ip ?").await.expect("help");
        assert!(said.contains(HELP_ASKED.trim_end()), "{said}");
        assert!(said.contains("route      IP routing table"), "{said}");
        assert!(!said.contains(NOT_TAKEN), "{said}");
    }
    // The command list by itself: the chat's, and not an assistant's over
    // the bridge, which keeps its lists.
    let list = asked(&dev, Reader::Chat, "?").await.expect("the list");
    assert!(
        list.contains("show        Show running system information"),
        "{list}"
    );
    let before = dev.asked().len();
    assert!(asked(&dev, Reader::Listed, "?").await.is_err());
    assert_eq!(dev.asked().len(), before, "nothing was sent");
}

/// Asking for help widens nothing: a line that changes a device is refused
/// with the help key as without it, and is never sent.
#[tokio::test]
async fn a_line_that_changes_a_device_is_refused_with_a_question_mark_too() {
    let dev = FakeDevice::start().await;
    for command in [
        "configure terminal ?",
        "reload ?",
        "clear counters ?",
        "write ?",
        "no ?",
        "copy running-config ?",
        "debug ip ?",
        "? reload",
        "?\nreload",
        "show ip ?; reload",
    ] {
        for reader in [Reader::Chat, Reader::Listed] {
            let why = asked(&dev, reader, command).await.unwrap_err();
            assert!(why.contains("was refused"), "{command}: {why}");
        }
    }
    assert!(dev.asked().is_empty(), "{:?}", dev.asked());
}

#[test]
fn the_help_key_alone_is_the_chat_s_on_a_network_device_and_never_a_shell_s() {
    assert!(chat::precheck("?").is_ok());
    assert!(chat::precheck(" ? ").is_ok());
    assert!(chat::allows(Family::CiscoIos, "?").is_ok());
    assert!(chat::allows(Family::FortiOs, "?").is_ok());
    assert!(chat::allows(Family::Junos, "?").is_ok());
    assert!(precheck("?").is_err());
    assert!(super::super::openwrt::allows("?").is_err());
    assert!(super::super::openwrt::allows("uci show ?").is_err());
    for not_help in ["??", "? ?", "?;", "help"] {
        assert!(chat::precheck(not_help).is_err(), "{not_help}");
    }
}
