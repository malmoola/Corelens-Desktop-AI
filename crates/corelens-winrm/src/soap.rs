//! The WS-Management messages of a remote shell, and what is read back.

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{input, Secret};

const SHELL: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell";
const CMD: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell/cmd";
const TRANSFER: &str = "http://schemas.xmlsoap.org/ws/2004/09/transfer";
/// The fault a read ends in when the script wrote nothing in its interval.
const QUIET: &str = "2150858793";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn envelope(url: &str, action: &str, shell: Option<&str>, options: &str, body: &str) -> String {
    envelope_within(url, action, shell, options, body, "PT20S")
}

/// An envelope whose operation the server may hold open for `within`, an
/// XML duration, before it answers that nothing happened.
fn envelope_within(
    url: &str,
    action: &str,
    shell: Option<&str>,
    options: &str,
    body: &str,
    within: &str,
) -> String {
    let selector = shell
        .map(|s| {
            format!(
                "<w:SelectorSet><w:Selector Name=\"ShellId\">{}</w:Selector></w:SelectorSet>",
                esc(s)
            )
        })
        .unwrap_or_default();
    format!(
        concat!(
            "<s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\"",
            " xmlns:a=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\"",
            " xmlns:w=\"http://schemas.dmtf.org/wbem/wsman/1/wsman.xsd\"",
            " xmlns:p=\"http://schemas.microsoft.com/wbem/wsman/1/wsman.xsd\"",
            " xmlns:rsp=\"{shell_ns}\"><s:Header><a:To>{url}</a:To>",
            "<a:ReplyTo><a:Address s:mustUnderstand=\"true\">http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</a:Address></a:ReplyTo>",
            "<w:MaxEnvelopeSize s:mustUnderstand=\"true\">153600</w:MaxEnvelopeSize>",
            "<a:MessageID>uuid:{id}</a:MessageID>",
            "<w:Locale s:mustUnderstand=\"false\" xml:lang=\"en-US\"/>",
            "<p:DataLocale s:mustUnderstand=\"false\" xml:lang=\"en-US\"/>",
            "<w:OperationTimeout>{within}</w:OperationTimeout>",
            "<w:ResourceURI s:mustUnderstand=\"true\">{cmd}</w:ResourceURI>",
            "<a:Action s:mustUnderstand=\"true\">{action}</a:Action>{selector}{options}",
            "</s:Header><s:Body>{body}</s:Body></s:Envelope>"
        ),
        shell_ns = SHELL,
        url = esc(url),
        id = Uuid::new_v4(),
        cmd = CMD,
        action = action,
        selector = selector,
        options = options,
        body = body,
        within = within,
    )
}

/// Text between an element's tags, with the five characters XML keeps
/// for itself written as their entities, pushed onto `out` a letter at a
/// time so that no copy of it is left anywhere else.
fn push_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
}

/// Opens the remote shell. Each secret is an environment variable of that
/// shell (MS-WSMV 2.2.4.37, `rsp:Environment`), which the script's first
/// lines read and remove ([`input::reads`]); a shell with no secret has no
/// such element. The envelope holds the values, so it is wiped when
/// dropped, and it is never put into an error or a log.
///
/// The caller has held every secret to [`input::refused`].
pub fn create(url: &str, secrets: &[Secret]) -> Zeroizing<String> {
    let mut body = Zeroizing::new(String::from("<rsp:Shell>"));
    if !secrets.is_empty() {
        // Room for all of it at once: a text that grows leaves what it
        // held behind where it was.
        let most: usize = secrets
            .iter()
            .map(|s| 80 + s.name.len() + 6 * s.value.len())
            .sum();
        body.reserve(most + 160);
        body.push_str("<rsp:Environment>");
        for s in secrets {
            body.push_str("<rsp:Variable Name=\"");
            body.push_str(&esc(&input::variable(&s.name)));
            body.push_str("\">");
            push_text(&mut body, &s.value);
            body.push_str("</rsp:Variable>");
        }
        body.push_str("</rsp:Environment>");
    }
    body.push_str("<rsp:InputStreams>stdin</rsp:InputStreams><rsp:OutputStreams>stdout stderr</rsp:OutputStreams></rsp:Shell>");
    Zeroizing::new(envelope(
        url,
        &format!("{TRANSFER}/Create"),
        None,
        "<w:OptionSet><w:Option Name=\"WINRS_NOPROFILE\">TRUE</w:Option><w:Option Name=\"WINRS_CODEPAGE\">65001</w:Option></w:OptionSet>",
        &body,
    ))
}

/// How PowerShell is started for a script: with no profile, never waiting
/// for a person, and reading its commands from standard input (`-Command -`,
/// about_PowerShell_exe: "If the value of Command is -, the command text is
/// read from standard input"). The command line is these words and nothing
/// else, whatever the script is.
///
/// No execution policy is named. What arrives on standard input is run as
/// commands, and an execution policy governs script files and the modules
/// a script loads, not a command (about_Execution_Policies: Restricted
/// "permits individual commands"). The server's own policy therefore
/// decides which modules a script may load, as its administrator set it.
pub(crate) const PROGRAM: &str = "powershell.exe";
pub(crate) const ARGUMENTS: &str = "-NoProfile -NonInteractive -Command -";

pub fn command(url: &str, shell: &str) -> String {
    envelope(
        url,
        &format!("{SHELL}/Command"),
        Some(shell),
        // Standard input as a pipe, which ends, and not as a console.
        "<w:OptionSet><w:Option Name=\"WINRS_CONSOLEMODE_STDIN\">FALSE</w:Option><w:Option Name=\"WINRS_SKIP_CMD_SHELL\">FALSE</w:Option></w:OptionSet>",
        &format!("<rsp:CommandLine><rsp:Command>{PROGRAM}</rsp:Command><rsp:Arguments>{ARGUMENTS}</rsp:Arguments></rsp:CommandLine>"),
    )
}

/// One piece of standard input, as the protocol carries every stream:
/// base64 (MS-WSMV 2.2.4.40, StreamType). `last` ends the stream.
pub fn send(url: &str, shell: &str, command: &str, piece: &str, last: bool) -> String {
    envelope(
        url,
        &format!("{SHELL}/Send"),
        Some(shell),
        "",
        &format!(
            "<rsp:Send><rsp:Stream Name=\"stdin\" CommandId=\"{}\"{}>{piece}</rsp:Stream></rsp:Send>",
            esc(command),
            if last { " End=\"true\"" } else { "" }
        ),
    )
}

/// How PowerShell is started to be typed into: no profile, and no
/// `-Command`, so that it reads its standard input as a person's lines,
/// writes its prompt and takes a statement over several lines. Checked
/// against a server with `examples/try_shell.rs`.
pub(crate) const TYPED_ARGUMENTS: &str = "-NoLogo -NoProfile";

pub fn typed_command(url: &str, shell: &str) -> String {
    envelope(
        url,
        &format!("{SHELL}/Command"),
        Some(shell),
        "<w:OptionSet><w:Option Name=\"WINRS_CONSOLEMODE_STDIN\">FALSE</w:Option><w:Option Name=\"WINRS_SKIP_CMD_SHELL\">FALSE</w:Option></w:OptionSet>",
        &format!("<rsp:CommandLine><rsp:Command>{PROGRAM}</rsp:Command><rsp:Arguments>{TYPED_ARGUMENTS}</rsp:Arguments></rsp:CommandLine>"),
    )
}

/// A read the server answers within `millis` where nothing was written.
pub fn receive_within(url: &str, shell: &str, command: &str, millis: u64) -> String {
    envelope_within(
        url,
        &format!("{SHELL}/Receive"),
        Some(shell),
        "",
        &format!(
            "<rsp:Receive><rsp:DesiredStream CommandId=\"{}\">stdout stderr</rsp:DesiredStream></rsp:Receive>",
            esc(command)
        ),
        &format!("PT{}.{:03}S", millis / 1000, millis % 1000),
    )
}

/// Ctrl+C for what the command is running (MS-WSMV 3.1.4.12).
pub fn interrupt(url: &str, shell: &str, command: &str) -> String {
    envelope(
        url,
        &format!("{SHELL}/Signal"),
        Some(shell),
        "",
        &format!(
            "<rsp:Signal CommandId=\"{}\"><rsp:Code>{SHELL}/signal/ctrl_c</rsp:Code></rsp:Signal>",
            esc(command)
        ),
    )
}

pub fn terminate(url: &str, shell: &str, command: &str) -> String {
    envelope(
        url,
        &format!("{SHELL}/Signal"),
        Some(shell),
        "",
        &format!(
            "<rsp:Signal CommandId=\"{}\"><rsp:Code>{SHELL}/signal/terminate</rsp:Code></rsp:Signal>",
            esc(command)
        ),
    )
}

pub fn delete(url: &str, shell: &str) -> String {
    envelope(url, &format!("{TRANSFER}/Delete"), Some(shell), "", "")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub text: String,
    /// The one that only says nothing was written yet.
    pub quiet: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub shell: Option<String>,
    pub command: Option<String>,
    /// Output as it came, base64, `true` for standard error.
    pub streams: Vec<(bool, String)>,
    pub done: bool,
    pub code: Option<i32>,
    pub fault: Option<Fault>,
}

/// The most of a server's own words that is repeated.
const MOST_WORDS: usize = 300;

/// A server's own words as they are repeated: on one line, no longer than
/// a message is, and in quotation marks that say whose they are.
pub fn theirs(text: &str) -> String {
    let one: String = text
        .chars()
        .map(|c| match c {
            '"' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return String::new();
    }
    let cut: String = words.chars().take(MOST_WORDS).collect();
    let more = if cut.len() < words.len() { "..." } else { "" };
    format!("the server's own words, not checked: \"{cut}{more}\"")
}

pub fn read(text: &str) -> Result<Reply, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| theirs(&e.to_string()))?;
    let mut r = Reply::default();
    let mut said = None;
    let mut code = String::new();
    for n in doc.descendants().filter(roxmltree::Node::is_element) {
        let value = || n.text().unwrap_or_default().trim().to_string();
        match n.tag_name().name() {
            "Selector" if n.attribute("Name") == Some("ShellId") => r.shell = Some(value()),
            "ShellId" => r.shell = Some(value()),
            "CommandId" => r.command = Some(value()),
            "Stream" => {
                let v = value();
                if !v.is_empty() {
                    r.streams.push((n.attribute("Name") == Some("stderr"), v));
                }
            }
            "CommandState" => {
                r.done = n
                    .attribute("State")
                    .is_some_and(|s| s.ends_with("/CommandState/Done"));
            }
            "ExitCode" => r.code = value().parse::<i64>().ok().map(|c| c as i32),
            "Fault"
                if n.tag_name().namespace() == Some("http://www.w3.org/2003/05/soap-envelope") =>
            {
                said.get_or_insert_with(String::new);
            }
            "WSManFault" => {
                code = n
                    .attribute("Code")
                    .unwrap_or_default()
                    .chars()
                    .filter(char::is_ascii_digit)
                    .take(12)
                    .collect();
            }
            "Text" if said.as_deref() == Some("") => said = Some(value()),
            _ => {}
        }
    }
    r.fault = said.map(|text| theirs(&text)).map(|text| Fault {
        quiet: code == QUIET,
        text: match (text.is_empty(), code.is_empty()) {
            (true, _) => format!("fault {code}"),
            (false, true) => text,
            (false, false) => format!("{text} (fault {code})"),
        },
    });
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:rsp=\"http://schemas.microsoft.com/wbem/wsman/1/windows/shell\"";

    fn secret(name: &str, value: &str) -> Secret {
        Secret {
            name: name.into(),
            value: Zeroizing::new(value.into()),
        }
    }

    #[test]
    fn a_shell_is_given_its_secrets_as_environment_variables_and_nothing_where_there_are_none() {
        let bare = create("https://server.example:5986/wsman", &[]);
        assert!(!bare.contains("Environment") && !bare.contains("Variable"));
        assert!(bare.contains("<rsp:Shell><rsp:InputStreams>stdin</rsp:InputStreams>"));

        let value = "it's-$not & <b> \"q\" caf\u{e9}";
        let made = create(
            "https://server.example:5986/wsman",
            &[
                secret("Secret1", value),
                secret("Secret2", "another-not-real"),
            ],
        );
        // Before the streams, one variable each, the value as XML text.
        assert!(made.contains(concat!(
            "<rsp:Shell><rsp:Environment>",
            "<rsp:Variable Name=\"CORELENS_SECRET_Secret1\">it&apos;s-$not &amp; &lt;b&gt; &quot;q&quot; caf\u{e9}</rsp:Variable>",
            "<rsp:Variable Name=\"CORELENS_SECRET_Secret2\">another-not-real</rsp:Variable>",
            "</rsp:Environment><rsp:InputStreams>stdin</rsp:InputStreams>"
        )));
        assert_eq!(made.matches("it&apos;s-$not").count(), 1);
        assert!(!made.contains(value));
        // A reader of XML gets the value back as it was.
        let doc = roxmltree::Document::parse(&made).unwrap();
        let read: Vec<(&str, &str)> = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "Variable")
            .map(|n| (n.attribute("Name").unwrap(), n.text().unwrap()))
            .collect();
        assert_eq!(
            read,
            [
                ("CORELENS_SECRET_Secret1", value),
                ("CORELENS_SECRET_Secret2", "another-not-real")
            ]
        );
    }

    #[test]
    fn output_and_the_ending_are_read() {
        let r = read(&format!("<s:Envelope {S}><s:Body><rsp:ReceiveResponse><rsp:Stream Name=\"stdout\" CommandId=\"c\">b2s=</rsp:Stream><rsp:Stream Name=\"stderr\" CommandId=\"c\" End=\"true\"/><rsp:CommandState CommandId=\"c\" State=\"http://schemas.microsoft.com/wbem/wsman/1/windows/shell/CommandState/Done\"><rsp:ExitCode>3</rsp:ExitCode></rsp:CommandState></rsp:ReceiveResponse></s:Body></s:Envelope>")).unwrap();
        assert_eq!(r.streams, vec![(false, "b2s=".to_string())]);
        assert!(r.done);
        assert_eq!(r.code, Some(3));
        assert_eq!(r.fault, None);
    }

    #[test]
    fn a_quiet_interval_is_told_from_a_refusal() {
        let fault = |code: &str| {
            read(&format!("<s:Envelope {S}><s:Body><s:Fault><s:Reason><s:Text xml:lang=\"en-US\">Why</s:Text></s:Reason><s:Detail><f:WSManFault xmlns:f=\"f\" Code=\"{code}\"/></s:Detail></s:Fault></s:Body></s:Envelope>"))
                .unwrap()
                .fault
                .unwrap()
        };
        assert!(fault(QUIET).quiet);
        assert!(!fault("5").quiet);
        assert_eq!(
            fault("5").text,
            "the server's own words, not checked: \"Why\" (fault 5)"
        );
    }

    #[test]
    fn powershell_is_started_by_one_plain_command_line() {
        let e = command("http://srv.example.test/wsman", "S");
        assert!(
            e.contains("<rsp:Command>powershell.exe</rsp:Command><rsp:Arguments>-NoProfile -NonInteractive -Command -</rsp:Arguments>"),
            "{e}"
        );
        // Nothing of a script is on it, and no execution policy of ours.
        let lower = e.to_ascii_lowercase();
        for never in ["executionpolicy", "-enc", "-file"] {
            assert!(!lower.contains(never), "{never}: {e}");
        }
    }

    /// Tags inside tags without end are an answer that is refused or read,
    /// never the end of the application.
    #[test]
    fn an_answer_nested_without_end_ends_nothing() {
        for deep in [
            "<a>".repeat(200_000),
            format!("{}{}", "<a>".repeat(200_000), "</a>".repeat(200_000)),
        ] {
            std::thread::Builder::new()
                .stack_size(512 * 1024)
                .spawn(move || {
                    let _ = read(&deep);
                })
                .unwrap()
                .join()
                .unwrap();
        }
    }

    #[test]
    fn a_servers_words_are_cut_and_said_to_be_its_own() {
        let said = theirs(&format!(
            "Access\n\u{1b}[31m \"denied\" {}",
            "x".repeat(900)
        ));
        assert!(said.starts_with("the server's own words, not checked: \"Access"));
        assert!(!said.contains('\n') && !said.contains('\u{1b}') && said.contains("'denied'"));
        assert!(said.chars().count() < 400);
        assert_eq!(theirs(" \n "), "");
    }

    #[test]
    fn every_message_is_well_formed() {
        for e in [
            create("http://srv.example.test/wsman", &[]).to_string(),
            command("http://srv.example.test/wsman", "S"),
            send("http://srv.example.test/wsman", "S", "C", "QQ==", true),
            receive_within("http://srv.example.test/wsman", "S", "C", 2_000),
            terminate("http://srv.example.test/wsman", "S", "C"),
            delete("http://srv.example.test/wsman", "S<&\""),
        ] {
            roxmltree::Document::parse(&e).unwrap();
        }
    }
}
