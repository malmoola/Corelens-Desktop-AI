//! VMware ESXi's shell, reached over SSH, as a session sees it.
//!
//! Written from VMware's public documentation: the vSphere Security guide
//! ("ESXi Shell" and "Using the ESXi Shell"), the ESXCLI reference for
//! `esxcli --formatter=json` and its `system version get`, `system hostname
//! get`, `network nic list`, `network ip interface ipv4 get`, `network ip
//! route ipv4 list` and `network ip neighbor list` namespaces, and the
//! vSphere Web Services API reference for `PhysicalNicHintInfo`, which
//! `vim-cmd hostsvc/net/query_networkhint` prints:
//! - the shell is BusyBox's `sh`, its prompt `[user@host:~] `;
//! - a command the shell does not have is `-sh: <word>: not found`;
//! - the shell pages nothing and has no privilege levels to enter;
//! - `exit` ends the session.
//!
//! Nothing here is hardware evidence: no reply was taken from a host.

pub(super) fn prompt(host: &str, user: &str) -> String {
    format!("[{user}@{host}:~] ")
}

pub(super) fn unknown(command: &str) -> String {
    let word = command.split_whitespace().next().unwrap_or(command);
    format!("-sh: {word}: not found\n")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use crate::network::{Device, DeviceSpec, Login};
    use crate::Console;

    /// The shell's prompt, its refusal, and no pager whatever length the
    /// device is given.
    #[test]
    fn the_shell_prompts_refuses_and_never_pages() {
        let mut spec: DeviceSpec = serde_yaml_ng::from_str(
            "{name: esx-01, address: 127.31.0.11, platform: esxi, page_lines: 2}",
        )
        .unwrap();
        spec.page_lines = Some(2);
        let mut replies = BTreeMap::new();
        replies.insert(
            "esxcli-formatter-json-system-hostname-get".to_string(),
            "a\nb\nc\nd".to_string(),
        );
        let login = Login {
            username: "root".into(),
            password: "p".into(),
            enable: None,
            enable_asks_user: false,
        };
        let mut c = Console::new(
            Arc::new(Device {
                spec,
                login,
                replies,
            }),
            "root",
            Arc::new(Mutex::new(Vec::new())),
        );
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("[root@esx-01:~] "));
        let said = |c: &mut Console, t: &str| String::from_utf8(c.input(t.as_bytes())).unwrap();
        assert!(said(&mut c, "show version\r").contains("-sh: show: not found\r\n[root@esx-01:~] "));
        assert!(
            said(&mut c, "esxcli --formatter=json system hostname get\r")
                .ends_with("d\r\n[root@esx-01:~] ")
        );
        said(&mut c, "exit\r");
        assert!(c.is_closed());
    }
}
