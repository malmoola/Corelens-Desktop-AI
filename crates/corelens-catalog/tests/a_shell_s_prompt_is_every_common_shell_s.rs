//! A shell's catalog names no `prompt_pattern`, so its privilege level's
//! pattern is the prompt both session engines wait for. It must be every
//! prompt the platform's shells draw by default, and never a JSON line,
//! which a looser pattern would end a reply at. Matched as the Rust
//! session engine matches it (case-blind, per line).

use std::path::PathBuf;

use corelens_catalog::load_dir;
use fancy_regex::Regex;

#[test]
fn a_shell_catalog_s_prompt_is_every_common_shell_s_and_never_a_json_line() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
    let catalogs = load_dir(&dir).unwrap();
    let shells: [(&str, &[&str]); 3] = [
        (
            "hosts",
            &[
                "root@pve:~# ",
                "admin@deb12:/var/log$ ",
                "[admin@rhel9 ~]$ ",
                "[root@rocky8 ~]# ",
                "[root@rocky8 network-scripts]# ",
                "host:~# ",
                "alpine:/etc$ ",
                "pi@raspberrypi ~ $ ",
                "user@suse:~> ",
            ],
        ),
        (
            "windows",
            &[
                "PS C:\\Users\\sim> ",
                "PS D:\\> ",
                "PS HKLM:\\SOFTWARE> ",
                "PS Microsoft.PowerShell.Core\\FileSystem::\\\\fs01\\share> ",
            ],
        ),
        ("esxi", &["[root@esxi01:~] "]),
    ];
    let replies = [
        r#"[{"ifindex":1,"ifname":"lo","flags":["LOOPBACK","UP"]}]"#,
        "}",
        "]",
        r#"  "Name": "vmnic0#""#,
        "#",
        "$ ",
        "> ",
        "    Directory: C:\\Users\\sim>",
        "Total: 3 $",
    ];
    for (os, prompts) in shells {
        let c = catalogs.iter().find(|c| c.os == os).unwrap();
        assert!(
            c.session.prompt_pattern.is_none(),
            "{os}: names its own prompt"
        );
        let pattern = c
            .session
            .privilege_levels
            .values()
            .map(|l| format!("(?:{})", l.pattern))
            .collect::<Vec<_>>()
            .join("|");
        let re = Regex::new(&format!("(?mi){pattern}")).unwrap();
        for p in prompts {
            assert!(
                re.is_match(&format!("output line\n{p}")).unwrap(),
                "{os}: {p:?} is not its prompt"
            );
        }
        for r in replies {
            assert!(
                !re.is_match(&format!("{r}\n")).unwrap(),
                "{os}: {r:?} is taken for its prompt"
            );
        }
    }
}
