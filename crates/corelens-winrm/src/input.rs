//! What PowerShell is given on standard input: the script as text, as it
//! was written, with the lines that go before and after it.
//!
//! PowerShell started with `-Command -` reads its commands from standard
//! input "one statement at a time, as though they were typed at the
//! PowerShell command prompt" (about_PowerShell_exe). Three things follow
//! from reading that way, and this text is built for each:
//!
//! - A statement that spans lines is run only when an empty line follows
//!   it; the end of the input does not run it. The script is therefore one
//!   statement, a block, with an empty line after it, and holds no empty
//!   line itself: one inside it would end the block half way.
//! - A statement that cannot be read is not run and the session goes on to
//!   its end, with an exit code that says nothing. The block therefore
//!   writes one line as it starts ([`STARTED`]), and a run without that
//!   line is a script that never ran.
//! - The exit code of such a session is 0 or 1 unless the input ends with
//!   `exit`: the block ends by `exit` with the script's own code.
//!
//! A secret is no part of this text. It is given to the server as an
//! environment variable of the remote shell PowerShell is started in
//! ([`variable`]; the shell's Create message carries it), and for each
//! one a line before the block ([`reads`]) fills a `SecureString` from
//! that variable, a letter at a time and through no cmdlet, and then
//! removes the variable: it is gone before the script's first line, and
//! from what the script starts. Standard input holds the names and never
//! a value, so a script PowerShell cannot read leaves nothing of a secret
//! to be taken as a command.
//!
//! A statement reading its value from standard input instead was tried
//! against a server and does not work: PowerShell has by then taken the
//! lines that follow as its own, and runs the value as a command.

use zeroize::Zeroizing;

use crate::Secret;

/// The line the block writes first on standard output. It is taken off
/// what the script wrote before that is handed on.
pub(crate) const STARTED: &str = "corelens: the script started";

/// What is set before the script: no progress bars in the output, the
/// first error ends the script, and what is written is UTF-8.
const BEFORE: [&str; 4] = [
    "$ProgressPreference = 'SilentlyContinue'",
    "$ErrorActionPreference = 'Stop'",
    "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false",
    "$global:LASTEXITCODE = 0",
];

/// The block's first line, and its last: the script's lines stand between
/// them as they were written.
pub(crate) const OPENS: &str =
    "try { [Console]::Out.WriteLine('corelens: the script started'); & {";
pub(crate) const CLOSES: &str = "} | Out-String -Stream -Width 400 | ForEach-Object { [Console]::Out.WriteLine($_.TrimEnd()) }; exit $global:LASTEXITCODE } catch { [Console]::Error.WriteLine(\"$_\"); [Console]::Error.WriteLine($_.InvocationInfo.PositionMessage); exit 1 }";

/// Whether a secret's name is one PowerShell takes as a variable's.
pub(crate) fn plain_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && n.chars().all(|c| c.is_ascii_alphanumeric())
        && n.starts_with(|c: char| c.is_ascii_alphabetic())
}

/// The environment variable of the remote shell that holds the secret
/// called `name` until the statement of [`reads`] has run.
pub(crate) fn variable(name: &str) -> String {
    format!("CORELENS_SECRET_{name}")
}

/// Why a secret cannot be given to a script, where it cannot. What is
/// said names the secret and never repeats its value.
pub(crate) fn refused(s: &Secret) -> Option<String> {
    if !plain_name(&s.name) {
        return Some(format!("`{}` is not a name a secret can have", s.name));
    }
    if s.value.is_empty() {
        return Some(format!(
            "the secret `{}` is empty, and an empty value cannot be given to a script",
            s.name
        ));
    }
    if s.value.chars().any(|c| c.is_control() && c != '\t') {
        return Some(format!(
            "the secret `{}` holds a line break or a control character, which cannot be given to a script",
            s.name
        ));
    }
    None
}

/// The statement that fills the secret's variable from its environment
/// variable, a letter at a time, and removes that one. It holds the name
/// and never the value, and it hands the value to no cmdlet.
pub(crate) fn reads(name: &str) -> String {
    let from = variable(name);
    format!(
        "${name} = New-Object System.Security.SecureString; foreach ($c in $env:{from}.ToCharArray()) {{ ${name}.AppendChar($c) }}; $c = $null; Remove-Item Env:{from}"
    )
}

/// What is written on standard error where a secret's variable holds
/// nothing once it has been read.
pub(crate) const NO_SECRET: &str = "corelens: the secret did not reach the server";

/// The statement that ends PowerShell, before the script's first line,
/// where the secret's variable is empty: its environment variable did not
/// arrive, and a script run without it would set an empty password.
pub(crate) fn holds(name: &str) -> String {
    format!("if (${name}.Length -eq 0) {{ [Console]::Error.WriteLine('{NO_SECRET}'); exit 3 }}")
}

/// Standard input for one script, or why it cannot be given this way.
pub(crate) fn text(script: &str, secrets: &[Secret]) -> Result<Zeroizing<String>, String> {
    let mut out = Zeroizing::new(String::new());
    for line in BEFORE {
        out.push_str(line);
        out.push_str("\r\n");
    }
    for s in secrets {
        if let Some(why) = refused(s) {
            return Err(why);
        }
        out.push_str(&reads(&s.name));
        out.push_str("\r\n");
        out.push_str(&holds(&s.name));
        out.push_str("\r\n");
    }
    // The lines as they were written, without the empty ones around them.
    let mut lines: Vec<&str> = script.lines().collect();
    let empty = |l: &str| l.trim().is_empty();
    while lines.last().is_some_and(|l| empty(l)) {
        lines.pop();
    }
    let lead = lines.iter().take_while(|l| empty(l)).count();
    lines.drain(..lead);
    if lines.is_empty() {
        return Err("there is no script".into());
    }
    if lines.iter().any(|l| empty(l)) {
        return Err("the script has an empty line in it. PowerShell reads a script given this way as if it were typed, and an empty line would end it half way: take the empty lines out".into());
    }
    if script.contains('\0') {
        return Err("the script holds a character that is no text".into());
    }
    out.push_str(OPENS);
    out.push_str("\r\n");
    for line in lines {
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str(CLOSES);
    // The empty line that runs the block.
    out.push_str("\r\n\r\n");
    Ok(out)
}

/// What the script wrote, without the line the block wrote first; `None`
/// where that line is not there, which is a script that never started.
pub(crate) fn written(stdout: &str) -> Option<&str> {
    let rest = stdout.strip_prefix(STARTED)?;
    if rest.is_empty() {
        return Some(rest);
    }
    rest.strip_prefix('\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(name: &str, value: &str) -> Secret {
        Secret {
            name: name.into(),
            value: Zeroizing::new(value.into()),
        }
    }

    #[test]
    fn a_secrets_name_cannot_carry_script() {
        assert!(plain_name("Secret1"));
        for n in ["", "1a", "a b", "a;b", "a$b", "env:x"] {
            assert!(!plain_name(n), "{n}");
            assert!(text("Get-Date", &[secret(n, "x")]).is_err(), "{n}");
        }
    }

    #[test]
    fn the_script_is_one_block_as_written_with_an_empty_line_after_it() {
        let script = "Get-Service |\n  Where-Object { $_.Status -eq 'Running' }\n";
        let given = text(script, &[]).unwrap();
        let lines: Vec<&str> = given.split("\r\n").collect();
        let at = lines.iter().position(|l| *l == OPENS).unwrap();
        assert_eq!(
            &lines[at..],
            [
                OPENS,
                "Get-Service |",
                "  Where-Object { $_.Status -eq 'Running' }",
                CLOSES,
                "",
                ""
            ]
        );
        // Nothing before the block spans a line, so each runs as it is read.
        assert!(lines[..at].iter().all(|l| !l.is_empty()));
        assert!(given.ends_with("\r\n\r\n"));
        assert!(OPENS.contains(STARTED));
    }

    #[test]
    fn an_empty_line_inside_a_script_is_refused_and_one_around_it_is_dropped() {
        assert!(text("\n\nGet-Date\n\n", &[]).is_ok());
        for bad in [
            "Get-Date\n\nGet-Service",
            "Get-Date\n   \nGet-Service",
            "",
            " \n ",
        ] {
            assert!(text(bad, &[]).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn standard_input_names_a_secret_and_never_holds_its_value() {
        let value = "it's-$not & <b> \"q\" caf\u{e9}";
        let script = "Set-Example -Password $Secret1 -Other $Secret2";
        let given = text(
            script,
            &[
                secret("Secret1", value),
                secret("Secret2", "another-not-real"),
            ],
        )
        .unwrap();
        let lines: Vec<&str> = given.split("\r\n").collect();
        let at = lines.iter().position(|l| *l == reads("Secret1")).unwrap();
        assert_eq!(
            lines[at],
            "$Secret1 = New-Object System.Security.SecureString; foreach ($c in $env:CORELENS_SECRET_Secret1.ToCharArray()) { $Secret1.AppendChar($c) }; $c = $null; Remove-Item Env:CORELENS_SECRET_Secret1"
        );
        // Every secret is read, and its variable gone, before the script's
        // first line.
        assert_eq!(lines[at + 2], reads("Secret2"));
        assert_eq!(lines[at + 4], OPENS);
        // No value is in it, whole or in part, and nothing reads a line of
        // standard input.
        for never in [
            value,
            "it's",
            "caf\u{e9}",
            "$not",
            "<b>",
            "another-not-real",
            "[Console]::In",
            "ReadLine",
            "ConvertTo-SecureString",
        ] {
            assert!(!given.contains(never), "{never}");
        }
        // It is the script's own text with those statements before it.
        let bare = text(script, &[]).unwrap();
        assert_eq!(
            *given,
            bare.replace(
                OPENS,
                &format!(
                    "{}\r\n{}\r\n{}\r\n{}\r\n{OPENS}",
                    reads("Secret1"),
                    holds("Secret1"),
                    reads("Secret2"),
                    holds("Secret2")
                )
            )
        );
    }

    #[test]
    fn an_empty_secret_ends_powershell_before_the_script() {
        let given = text("Set-Example -Password $Secret1", &[secret("Secret1", "x")]).unwrap();
        let lines: Vec<&str> = given.split("\r\n").collect();
        let at = lines.iter().position(|l| *l == reads("Secret1")).unwrap();
        assert_eq!(
            lines[at + 1],
            "if ($Secret1.Length -eq 0) { [Console]::Error.WriteLine('corelens: the secret did not reach the server'); exit 3 }"
        );
        assert_eq!(lines[at + 2], OPENS);
    }

    #[test]
    fn a_secret_with_a_line_break_or_a_control_character_is_refused() {
        for broken in [
            "two\nlines",
            "a\rb",
            "ends\r\n",
            "nul\0",
            "\u{85}x",
            "esc\u{1b}",
            "",
        ] {
            let s = secret("Secret1", broken);
            let why = refused(&s).expect(broken);
            assert_eq!(text("Get-Date", &[s]).unwrap_err(), why);
            assert!(why.contains("Secret1"), "{why}");
            // What refuses a value does not repeat it.
            assert!(broken.is_empty() || !why.contains(broken), "{why}");
        }
        let why = refused(&secret("Secret1", "two\nlines")).unwrap();
        assert!(why.contains("line break"), "{why}");
        assert_eq!(refused(&secret("Secret1", " a\tb ")), None);
    }

    #[test]
    fn the_first_line_written_is_taken_off() {
        assert_eq!(written(&format!("{STARTED}\nready\n")), Some("ready\n"));
        assert_eq!(written(STARTED), Some(""));
        assert_eq!(written("ready\n"), None);
        assert_eq!(written(""), None);
        assert_eq!(written(&format!("{STARTED} and more")), None);
    }
}
