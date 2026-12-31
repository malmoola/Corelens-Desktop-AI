//! What PowerShell is given on standard input: the script as text, as it
//! was written, with the lines that go before and after it; and the line
//! PowerShell is started with.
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
//!   writes one line as it starts ([`STARTED`], with the number of its
//!   process), and a run without that line is a script that never ran.
//! - The exit status that reaches this side is not the script's: the
//!   server's SSH service hands the line to the account's default shell,
//!   and where that is PowerShell every failure comes back as 1. The
//!   block therefore writes its own code on a last line ([`ENDED`]).
//!
//! A secret is no part of this text. It is given to the server as an
//! environment variable of the process PowerShell is started from
//! ([`variable`]): the line that starts PowerShell first reads one line
//! of standard input for each secret into that variable, says it is
//! ready, and only then starts the PowerShell that reads the script
//! ([`start_line`]). For each secret a line before the block ([`reads`])
//! fills a `SecureString` from that variable, a letter at a time and
//! through no cmdlet, and then removes the variable from the PowerShell
//! that reads the script: there it is gone before the script's first
//! line, and from what the script starts. The process that PowerShell was
//! started from, which read the secret, keeps the variable in its own
//! environment until the script has ended: for that long it can be read
//! there by whoever may read that process's memory, an administrator of
//! the server or the same account. It is on no command line. The script's
//! text holds the names and never a value, so a script PowerShell cannot
//! read leaves nothing of a secret to be taken as a command.
//!
//! A statement of the script reading its value from standard input
//! instead was tried against a server and does not work: PowerShell has
//! by then taken the lines that follow as its own. Nor does the server's
//! SSH service take an environment variable from this side as it is
//! installed.

use zeroize::Zeroizing;

use super::session::Secret;

/// What the line the block writes first on standard output begins with;
/// the number of its process follows. It is taken off what the script
/// wrote before that is handed on.
pub(crate) const STARTED: &str = "corelens: the script started";

/// What the line the block writes last on standard output begins with;
/// the script's exit code follows.
pub(crate) const ENDED: &str = "corelens: the script ended";

/// What the line that starts PowerShell writes once its input is read as
/// UTF-8 and it holds every secret: the script is sent after it.
pub(crate) const READY: &str = "corelens: ready";

/// The line that starts the PowerShell a script is read by. It reads the
/// same to every shell, and is sent by itself only through a shell that
/// is not known, for a script in ASCII that is given no secret: its
/// input is read in the server's own code page.
pub(crate) const PLAIN: &str = "powershell.exe -NoProfile -NonInteractive -Command -";

/// The shell a server's SSH service hands a line to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefaultShell {
    /// `cmd.exe`, as the service is installed.
    Cmd,
    /// Windows PowerShell or PowerShell.
    PowerShell,
}

/// The line that says which shell reads it: `cmd.exe` puts the system's
/// name where the first word is, PowerShell writes that word as it is and
/// its own version's first number for the second.
pub(crate) const WHICH_SHELL: &str = "echo %OS% $PSVersionTable.PSVersion.Major";

/// Which shell answered [`WHICH_SHELL`] with `said`, where it is one a
/// secret can be handed through.
pub(crate) fn shell_that_said(said: &str) -> Option<DefaultShell> {
    let words: Vec<&str> = said.split_whitespace().collect();
    match words.as_slice() {
        ["Windows_NT", "$PSVersionTable.PSVersion.Major"] => Some(DefaultShell::Cmd),
        ["%OS%", n] if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => {
            Some(DefaultShell::PowerShell)
        }
        _ => None,
    }
}

/// The line that starts PowerShell for a script given the secrets called
/// `names`, as `shell` has to be handed it: standard input is set to be
/// read as UTF-8, which the PowerShell started after it inherits and
/// which no line of the script itself can still change; one line of
/// standard input is read into each secret's environment variable;
/// [`READY`] is written; and then the PowerShell that reads the script is
/// started. It holds the names and never a value, and with no secret it
/// is the same line for every script.
pub(crate) fn start_line(shell: DefaultShell, names: &[&str]) -> String {
    let mut does =
        String::from("[Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false; ");
    for name in names {
        does.push_str(&format!(
            "$env:{} = [Console]::In.ReadLine(); ",
            variable(name)
        ));
    }
    // The quote that stands inside the quoted command: PowerShell doubles
    // a single quote inside single quotes, and cmd.exe passes single
    // quotes inside double quotes as they are.
    let (around, inside) = match shell {
        DefaultShell::PowerShell => ('\'', "''"),
        DefaultShell::Cmd => ('"', "'"),
    };
    does.push_str(&format!(
        "[Console]::Out.WriteLine({inside}{READY}{inside}); {PLAIN}; exit $LASTEXITCODE"
    ));
    // PowerShell as the default shell gives back 1 for every failure of
    // the line it was handed unless the line itself ends with the code;
    // cmd.exe gives back the code of what it ran.
    let ends = match shell {
        DefaultShell::PowerShell => "; exit $LASTEXITCODE",
        DefaultShell::Cmd => "",
    };
    format!("powershell.exe -NoProfile -NonInteractive -Command {around}{does}{around}{ends}")
}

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
    "try { [Console]::Out.WriteLine('corelens: the script started ' + $PID); & {";
pub(crate) const CLOSES: &str = "} | Out-String -Stream -Width 400 | ForEach-Object { [Console]::Out.WriteLine($_.TrimEnd()) }; [Console]::Out.WriteLine('corelens: the script ended ' + $global:LASTEXITCODE); exit $global:LASTEXITCODE } catch { [Console]::Error.WriteLine(\"$_\"); [Console]::Error.WriteLine($_.InvocationInfo.PositionMessage); [Console]::Out.WriteLine('corelens: the script ended 1'); exit 1 }";

/// Whether a secret's name is one PowerShell takes as a variable's.
pub(crate) fn plain_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && n.chars().all(|c| c.is_ascii_alphanumeric())
        && n.starts_with(|c: char| c.is_ascii_alphabetic())
}

/// The environment variable that holds the secret called `name` until
/// the statement of [`reads`] has run.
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

/// The line the block wrote first, found in what a script wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    /// The number of the process that wrote it.
    pub pid: u32,
    /// What stood before the line: nothing of the script's, which writes
    /// that line first, but what a shell wrote on the way to it.
    pub before: String,
    /// What the script wrote after it.
    pub after: String,
}

/// The first line of `stdout` that is the one the block writes first,
/// wherever a line begins: a shell may have written before it. A line
/// with no end yet is taken only where `over` says nothing more comes,
/// since the number on it may still be arriving. `None` where there is no
/// such line, which is a script that never started.
pub(crate) fn written(stdout: &str, over: bool) -> Option<Written> {
    let mut at = 0;
    while at < stdout.len() {
        let (line, next) = match stdout[at..].find('\n') {
            Some(end) => (&stdout[at..at + end], Some(at + end + 1)),
            None => (&stdout[at..], None),
        };
        if next.is_some() || over {
            let pid = line
                .trim_end_matches('\r')
                .strip_prefix(STARTED)
                .and_then(|rest| rest.strip_prefix(' '))
                .and_then(|pid| pid.trim_end().parse().ok());
            if let Some(pid) = pid {
                return Some(Written {
                    pid,
                    before: stdout[..at].to_string(),
                    after: next.map_or("", |n| &stdout[n..]).to_string(),
                });
            }
        }
        at = next?;
    }
    None
}

/// Where what follows the line [`READY`] begins in `out`: past the end
/// of that line, which has to have come whole.
pub(crate) fn after_ready(out: &[u8]) -> Option<usize> {
    let mut at = 0;
    while let Some(end) = out[at..].iter().position(|b| *b == b'\n') {
        let line = &out[at..at + end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if String::from_utf8_lossy(line).trim_end() == READY {
            return Some(at + end + 1);
        }
        at += end + 1;
    }
    None
}

/// The line that ends the process `pid` on the server, and what it
/// started, as `shell` has to be handed it: PowerShell as the service
/// starts it makes 0 or 1 of a program's exit code unless the line gives
/// the code on itself.
pub(crate) fn end_line(shell: Option<&DefaultShell>, pid: u32) -> String {
    match shell {
        Some(DefaultShell::PowerShell) => format!("{END} {pid}; exit $LASTEXITCODE"),
        _ => format!("{END} {pid}"),
    }
}

/// What ends a process and those it started, before its number.
pub(crate) const END: &str = "taskkill /T /F /PID";

/// Whether the exit status of [`end_line`] says the process is gone: 0,
/// it was ended; 128, there is no process of that number. No status, or
/// any other, says nothing of it.
pub(crate) fn ended_by(status: Option<u32>) -> bool {
    matches!(status, Some(0 | 128))
}

/// What the script wrote without the line the block wrote last, and the
/// code on that line; no code where the line is not there, which is a
/// script that ended PowerShell itself or was ended.
pub(crate) fn finished(written: &str) -> (&str, Option<i32>) {
    let body = written.strip_suffix('\n').unwrap_or(written);
    let (before, last) = match body.rsplit_once('\n') {
        Some((before, last)) => (before, last),
        None => ("", body),
    };
    match last
        .strip_prefix(ENDED)
        .and_then(|code| code.trim().parse().ok())
    {
        Some(code) if before.is_empty() => ("", Some(code)),
        Some(code) => (&written[..before.len() + 1], Some(code)),
        None => (written, None),
    }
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
        assert!(CLOSES.contains(ENDED));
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
            "Read-Host",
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
    fn the_first_line_written_is_taken_off_and_names_the_process() {
        let found = |text: &str, over| written(text, over).map(|w| (w.pid, w.before, w.after));
        assert_eq!(
            found(&format!("{STARTED} 4120\nready\n"), false),
            Some((4120, String::new(), "ready\n".into()))
        );
        // Wherever a line begins: after the end of a line that came late,
        // after what a shell wrote on the way.
        assert_eq!(
            found(&format!("\n{STARTED} 4120\r\nready\n"), false),
            Some((4120, "\n".into(), "ready\n".into()))
        );
        assert_eq!(
            found(&format!("Welcome\n{STARTED} 9\n"), false),
            Some((9, "Welcome\n".into(), String::new()))
        );
        // A line with no end yet may still be growing: it is taken only
        // once nothing more comes.
        assert_eq!(found(&format!("{STARTED} 41"), false), None);
        assert_eq!(
            found(&format!("{STARTED} 7"), true),
            Some((7, String::new(), String::new()))
        );
        for not in [
            "ready\n".to_string(),
            String::new(),
            STARTED.to_string(),
            format!("{STARTED} and more\n"),
            format!("{STARTED}4120\n"),
            format!("it said {STARTED} 4120\n"),
        ] {
            assert_eq!(found(&not, true), None, "{not:?}");
        }
    }

    #[test]
    fn the_ready_line_is_read_through_its_end() {
        assert_eq!(after_ready(b"corelens: ready"), None);
        assert_eq!(after_ready(b"corelens: ready\r"), None);
        assert_eq!(after_ready(b"corelens: ready\r\n"), Some(17));
        assert_eq!(after_ready(b"corelens: ready\r\nnext"), Some(17));
        assert_eq!(after_ready(b"banner\ncorelens: ready\n"), Some(23));
        assert_eq!(after_ready(b"not corelens: ready\n"), None);
    }

    /// The process is known to be gone by the status of the line that
    /// ends it, which reads the same in every language of the server.
    #[test]
    fn a_process_is_known_gone_by_the_exit_status_of_what_ended_it() {
        assert!(ended_by(Some(0)) && ended_by(Some(128)));
        assert!(!ended_by(Some(1)) && !ended_by(None));
        assert_eq!(end_line(None, 7), "taskkill /T /F /PID 7");
        assert_eq!(
            end_line(Some(&DefaultShell::Cmd), 7),
            "taskkill /T /F /PID 7"
        );
        assert_eq!(
            end_line(Some(&DefaultShell::PowerShell), 7),
            "taskkill /T /F /PID 7; exit $LASTEXITCODE"
        );
    }

    #[test]
    fn the_last_line_written_is_taken_off_and_holds_the_code() {
        assert_eq!(finished(&format!("a\nb\n{ENDED} 9\n")), ("a\nb\n", Some(9)));
        assert_eq!(finished(&format!("{ENDED} 0\n")), ("", Some(0)));
        assert_eq!(finished(&format!("a\n{ENDED} 0")), ("a\n", Some(0)));
        // A line of the script's own that looks like it, before the last
        // one, is the script's.
        let own = format!("{ENDED} 0\nmore\n");
        assert_eq!(finished(&own), (own.as_str(), None));
        assert_eq!(finished("a\nb\n"), ("a\nb\n", None));
        assert_eq!(finished(""), ("", None));
        let odd = format!("{ENDED} soon\n");
        assert_eq!(finished(&odd), (odd.as_str(), None));
    }

    #[test]
    fn the_shell_is_told_by_what_it_makes_of_one_line() {
        assert_eq!(
            shell_that_said("Windows_NT $PSVersionTable.PSVersion.Major\r\n"),
            Some(DefaultShell::Cmd)
        );
        assert_eq!(
            shell_that_said("%OS%\r\n5\r\n"),
            Some(DefaultShell::PowerShell)
        );
        assert_eq!(shell_that_said("%OS%\n7\n"), Some(DefaultShell::PowerShell));
        // A shell of another family leaves the second word half eaten.
        for other in [
            "%OS% .PSVersion.Major\n",
            "",
            "5\n",
            "%OS%\n",
            "Windows_NT 5\n",
        ] {
            assert_eq!(shell_that_said(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_line_that_starts_powershell_reads_each_secret_and_names_no_value() {
        let ps = start_line(DefaultShell::PowerShell, &["Secret1", "Secret2"]);
        assert_eq!(
            ps,
            "powershell.exe -NoProfile -NonInteractive -Command '[Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false; $env:CORELENS_SECRET_Secret1 = [Console]::In.ReadLine(); $env:CORELENS_SECRET_Secret2 = [Console]::In.ReadLine(); [Console]::Out.WriteLine(''corelens: ready''); powershell.exe -NoProfile -NonInteractive -Command -; exit $LASTEXITCODE'; exit $LASTEXITCODE"
        );
        // Nothing in it would end the quoting PowerShell reads it in, and
        // after the quote it ends with the code of what it started.
        let ends = "'; exit $LASTEXITCODE";
        assert!(ps.ends_with(ends));
        let inner = &ps
            ["powershell.exe -NoProfile -NonInteractive -Command '".len()..ps.len() - ends.len()];
        assert!(!inner.replace("''", "").contains('\''));
        assert!(!ps.contains('"'));
        let cmd = start_line(DefaultShell::Cmd, &["Secret1"]);
        assert_eq!(
            cmd,
            "powershell.exe -NoProfile -NonInteractive -Command \"[Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false; $env:CORELENS_SECRET_Secret1 = [Console]::In.ReadLine(); [Console]::Out.WriteLine('corelens: ready'); powershell.exe -NoProfile -NonInteractive -Command -; exit $LASTEXITCODE\""
        );
        // Nothing in it means anything to cmd.exe inside the one pair of
        // double quotes: no percent sign, no caret, no second pair. And
        // nothing follows the pair: cmd.exe gives back the code itself.
        assert_eq!(cmd.matches('"').count(), 2);
        assert!(cmd.ends_with('"'));
        assert!(!cmd.contains('%') && !cmd.contains('^'));
    }
}
