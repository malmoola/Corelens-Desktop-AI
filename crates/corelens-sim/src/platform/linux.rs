//! A Linux host's shell (Debian, Ubuntu, Proxmox VE), reached over SSH,
//! as a session sees it.
//!
//! Written from public documentation: the GNU Bash manual (prompt and
//! the `command not found` message), iproute2's `ip(8)` and `bridge(8)`
//! manual pages for `-j` (JSON) output of `ip link`, `ip addr`, `ip
//! neigh`, `ip route show table all` and `bridge fdb show`, lldpd's
//! `lldpcli(8)` for `show neighbors -f json`, and Proxmox VE's
//! administration guide for `pveversion`:
//! - the prompt is Debian's default `user@host:~$ `;
//! - a command the shell does not have is `bash: <word>: command not
//!   found`;
//! - the shell pages nothing and has no privilege levels to enter;
//! - `exit` ends the session.
//!
//! Nothing here is hardware evidence: no reply was taken from a host.

pub(super) fn prompt(host: &str, user: &str) -> String {
    format!("{user}@{host}:~$ ")
}

pub(super) fn unknown(command: &str) -> String {
    let word = command.split_whitespace().next().unwrap_or(command);
    format!("bash: {word}: command not found\n")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use crate::network::{Device, DeviceSpec, Login};
    use crate::Console;

    /// Debian's prompt, bash's refusal, and no pager whatever length the
    /// device is given.
    #[test]
    fn the_shell_prompts_refuses_and_never_pages() {
        let spec: DeviceSpec = serde_yaml_ng::from_str(
            "{name: pve-1, address: 127.31.0.12, platform: linux, page_lines: 2}",
        )
        .unwrap();
        let mut replies = BTreeMap::new();
        replies.insert("ip-j-link".to_string(), "a\nb\nc\nd".to_string());
        let login = Login {
            username: "sim".into(),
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
            "sim",
            Arc::new(Mutex::new(Vec::new())),
        );
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("sim@pve-1:~$ "));
        let said = |c: &mut Console, t: &str| String::from_utf8(c.input(t.as_bytes())).unwrap();
        assert!(said(&mut c, "pveversion\r")
            .contains("bash: pveversion: command not found\r\nsim@pve-1:~$ "));
        assert!(said(&mut c, "ip -j link\r").ends_with("d\r\nsim@pve-1:~$ "));
        said(&mut c, "exit\r");
        assert!(c.is_closed());
    }
}
