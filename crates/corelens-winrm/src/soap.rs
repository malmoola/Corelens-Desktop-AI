//! The WS-Management messages of a remote shell, and what is read back.

use uuid::Uuid;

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
            "<w:OperationTimeout>PT20S</w:OperationTimeout>",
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
    )
}

pub fn create(url: &str) -> String {
    envelope(
        url,
        &format!("{TRANSFER}/Create"),
        None,
        "<w:OptionSet><w:Option Name=\"WINRS_NOPROFILE\">TRUE</w:Option><w:Option Name=\"WINRS_CODEPAGE\">65001</w:Option></w:OptionSet>",
        "<rsp:Shell><rsp:InputStreams>stdin</rsp:InputStreams><rsp:OutputStreams>stdout stderr</rsp:OutputStreams></rsp:Shell>",
    )
}

/// How PowerShell is started for a script. No execution policy is named:
/// the loader is a command given on the command line and the script is
/// read from standard input, and an execution policy governs script files
/// and the modules a script loads, not a command (about_Execution_Policies:
/// Restricted "permits individual commands"). The server's own policy
/// therefore decides which modules a script may load, as its
/// administrator set it.
pub(crate) const ARGUMENTS: &str = "-NoProfile -NonInteractive -EncodedCommand";

pub fn command(url: &str, shell: &str, encoded: &str) -> String {
    envelope(
        url,
        &format!("{SHELL}/Command"),
        Some(shell),
        // Standard input as a pipe, which ends, and not as a console.
        "<w:OptionSet><w:Option Name=\"WINRS_CONSOLEMODE_STDIN\">FALSE</w:Option><w:Option Name=\"WINRS_SKIP_CMD_SHELL\">FALSE</w:Option></w:OptionSet>",
        &format!("<rsp:CommandLine><rsp:Command>powershell.exe</rsp:Command><rsp:Arguments>{ARGUMENTS} {encoded}</rsp:Arguments></rsp:CommandLine>"),
    )
}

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

pub fn receive(url: &str, shell: &str, command: &str) -> String {
    envelope(
        url,
        &format!("{SHELL}/Receive"),
        Some(shell),
        "",
        &format!(
            "<rsp:Receive><rsp:DesiredStream CommandId=\"{}\">stdout stderr</rsp:DesiredStream></rsp:Receive>",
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

pub fn read(text: &str) -> Result<Reply, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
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
            "WSManFault" => code = n.attribute("Code").unwrap_or_default().to_string(),
            "Text" if said.as_deref() == Some("") => said = Some(value()),
            _ => {}
        }
    }
    r.fault = said.map(|text| Fault {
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
        assert_eq!(fault("5").text, "Why (fault 5)");
    }

    #[test]
    fn powershell_is_started_under_the_servers_own_execution_policy() {
        let e = command("http://srv.example.test/wsman", "S", "QQ==");
        assert!(
            e.contains(
                "<rsp:Arguments>-NoProfile -NonInteractive -EncodedCommand QQ==</rsp:Arguments>"
            ),
            "{e}"
        );
        assert!(!e.to_ascii_lowercase().contains("executionpolicy"), "{e}");
    }

    #[test]
    fn every_message_is_well_formed() {
        for e in [
            create("http://srv.example.test/wsman"),
            command("http://srv.example.test/wsman", "S", "QQ=="),
            send("http://srv.example.test/wsman", "S", "C", "QQ==", true),
            receive("http://srv.example.test/wsman", "S", "C"),
            terminate("http://srv.example.test/wsman", "S", "C"),
            delete("http://srv.example.test/wsman", "S<&\""),
        ] {
            roxmltree::Document::parse(&e).unwrap();
        }
    }
}
