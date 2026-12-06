//! Windows over its OpenSSH server with Windows PowerShell 5.1 as the
//! default shell, as a session sees it.
//!
//! Written from Microsoft's public documentation: "OpenSSH Server
//! configuration for Windows" (the `DefaultShell` registry value),
//! "about_Prompts" (the default `PS <path>> ` prompt), the
//! CommandNotFoundException error record PowerShell 5.1 writes for an
//! unknown command, and the NetAdapter, NetTCPIP and `ConvertTo-Json`
//! cmdlet references for the replies:
//! - the prompt is `PS C:\Users\<user>> `, the user's home as the
//!   location;
//! - an unknown command is the `... is not recognized as the name of a
//!   cmdlet ...` error record with its position and category lines;
//! - PowerShell pages nothing in a session and has no privilege levels to
//!   enter;
//! - `exit` ends the session.
//!
//! Nothing here is hardware evidence: no reply was taken from a host.

pub(super) fn prompt(user: &str) -> String {
    format!("PS C:\\Users\\{user}> ")
}

pub(super) fn unknown(command: &str) -> String {
    let word = command.split_whitespace().next().unwrap_or(command);
    let marks = "~".repeat(word.chars().count());
    format!(
        "{word} : The term '{word}' is not recognized as the name of a cmdlet, function, script file, or operable program. Check the spelling of the name, or if a path was included, verify that the path is correct and try again.\nAt line:1 char:1\n+ {command}\n+ {marks}\n    + CategoryInfo          : ObjectNotFound: ({word}:String) [], CommandNotFoundException\n    + FullyQualifiedErrorId : CommandNotFoundException\n \n"
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use crate::network::{Device, DeviceSpec, Login};
    use crate::Console;

    /// PowerShell's prompt, its error record for an unknown command, a
    /// piped command answered whole, and no pager.
    #[test]
    fn powershell_prompts_refuses_and_never_pages() {
        let spec: DeviceSpec = serde_yaml_ng::from_str(
            "{name: WIN-1, address: 127.31.0.13, platform: windows, page_lines: 2}",
        )
        .unwrap();
        let mut replies = BTreeMap::new();
        replies.insert(
            "get-netadapter-convertto-json".to_string(),
            "[\n{\n}\n]".to_string(),
        );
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
            .ends_with("PS C:\\Users\\sim> "));
        let said = |c: &mut Console, t: &str| String::from_utf8(c.input(t.as_bytes())).unwrap();
        let refused = said(&mut c, "show version\r");
        assert!(
            refused.contains("show : The term 'show' is not recognized as the name of a cmdlet"),
            "{refused:?}"
        );
        assert!(
            refused.contains("CommandNotFoundException\r\n"),
            "{refused:?}"
        );
        assert!(
            said(&mut c, "Get-NetAdapter | ConvertTo-Json\r").ends_with("]\r\nPS C:\\Users\\sim> ")
        );
        said(&mut c, "exit\r");
        assert!(c.is_closed());
    }
}
