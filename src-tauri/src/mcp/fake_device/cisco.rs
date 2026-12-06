use super::*;

pub(super) const IOS_VERSION: &str = "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(4)E7, RELEASE SOFTWARE (fc2)\r\nSW1 uptime is 3 weeks\r\ncisco WS-C2960X-24TS-L (APM86XXX) processor (revision A0) with 524288K bytes of memory.\r\nProcessor board ID FAKE0000001\r\n";
pub(super) const NXOS_VERSION: &str = "Cisco Nexus Operating System (NX-OS) Software\r\nTAC support: http://www.cisco.com/tac\r\nSoftware\r\n  NXOS: version 9.3(8)\r\nHardware\r\n  cisco Nexus9000 C93180YC-EX chassis\r\n";

/// The user checkpoints NX-OS keeps at once. Cisco's NX-API reference for
/// the Nexus 3000 and 9000 ("Configuring Checkpoints and Rollback") gives
/// ten, and says a command to create another is ignored; how a device
/// prints that has not been captured, so this fake prints nothing and
/// makes none.
pub(super) const NXOS_CHECKPOINT_LIMIT: usize = 10;

pub(super) fn ios_running(archive: bool) -> Vec<String> {
    let mut lines: Vec<String> = [
        "hostname SW1".to_string(),
        "enable secret 9 $9$fixturefixturefixture".into(),
        format!("username reader privilege 15 password 0 {PASSWORD}"),
        format!("snmp-server community {COMMUNITY} RO"),
        "interface GigabitEthernet1/0/1".into(),
        " description uplink to RTR1".into(),
        " switchport mode trunk".into(),
        "interface GigabitEthernet1/0/24".into(),
        " description spare".into(),
        " shutdown".into(),
        "interface Vlan10".into(),
        " ip address 192.0.2.10 255.255.255.0".into(),
        format!(" description uplink, the old password was {ENABLE_SECRET}"),
        "ip default-gateway 192.0.2.1".into(),
        "line vty 0 4".into(),
        " login local".into(),
        " transport input ssh".into(),
    ]
    .into();
    if archive {
        lines.push("archive".into());
        lines.push(" path flash:archive".into());
    }
    lines
}

pub(super) fn render_cisco(kind: FakeKind, lines: &[String]) -> String {
    let body: String = lines.iter().map(|l| format!("{l}\r\n")).collect();
    match kind {
        FakeKind::NxOs => format!("!Command: show running-config\r\n!Time: Mon Oct 20 10:00:00 2026\r\n\r\nversion 9.3(8)\r\n{body}"),
        FakeKind::AosCx => format!("Current configuration:\r\n!\r\n!Version ArubaOS-CX FL.10.10.1000\r\n{body}"),
        _ => format!("Building configuration...\r\n\r\nCurrent configuration : {} bytes\r\n!\r\n{body}end\r\n", body.len()),
    }
}

/// What IOS's `show archive config differences <first> <second>` prints:
/// under "Contextual Config Diffs:", each line only the second holds with
/// `+` and each only the first holds with `-`, a changed block's line
/// above its own lines as context and the mark set in after the indent,
/// as Cisco's examples show it.
pub(super) fn archive_differences(first: &[String], second: &[String]) -> String {
    let diff = diff::tree_diff(
        &diff::parse(&first.join("\n")),
        &diff::parse(&second.join("\n")),
    );
    let mut out = String::from("Contextual Config Diffs:\r\n");
    for d in diff {
        let line = match (d.mark.as_str(), d.text.strip_prefix(' ')) {
            (" ", _) => d.text.clone(),
            (mark, Some(child)) => format!(" {mark}{child}"),
            (mark, None) => format!("{mark}{}", d.text),
        };
        out.push_str(&format!("{line}\r\n"));
    }
    out
}
