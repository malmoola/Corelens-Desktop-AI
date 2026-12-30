//! What goes into a line only when it is sent: a secret the engineer typed
//! on the card, and a certificate an earlier step printed.

use std::collections::BTreeMap;

use zeroize::Zeroizing;

use crate::mcp::changes::secret_lines::SLOT;

/// The certificate or certificate request in what a step printed, whole and
/// as it was written, or why there is none to hand on. Both are public.
/// Anything with a private key in it is not handed on at all.
pub fn certificate_in(output: &str) -> Result<String, String> {
    if output.contains("PRIVATE KEY") {
        return Err("what it printed holds a private key, which is never handed on".into());
    }
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    for kind in [
        "CERTIFICATE REQUEST",
        "NEW CERTIFICATE REQUEST",
        "CERTIFICATE",
    ] {
        let (open, close) = (
            format!("-----BEGIN {kind}-----"),
            format!("-----END {kind}-----"),
        );
        // It can stand in quotes, inside a configuration's line.
        let Some(from) = lines.iter().position(|l| l.contains(&open)) else {
            continue;
        };
        let Some(to) = lines[from..].iter().position(|l| l.contains(&close)) else {
            return Err("the certificate it printed is cut off".into());
        };
        let body: String = lines[from + 1..from + to].concat();
        let plain = !body.is_empty()
            && body
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='));
        if !plain {
            return Err("the certificate it printed is not one Corelens can read".into());
        }
        let mut out = format!("{open}\n");
        for chunk in body.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
            out.push('\n');
        }
        out.push_str(&close);
        return Ok(out);
    }
    Err("it printed no certificate and no certificate request".into())
}

/// The parameters of a cmdlet that take a password as a SecureString.
const SECURE: &[&str] = &[
    "-accountpassword",
    "-password",
    "-newpassword",
    "-oldpassword",
    "-securepassword",
    "-safemodeadministratorpassword",
];

/// A PowerShell line as it is sent, and the secrets that go beside it.
#[derive(Debug, Default)]
pub struct Script {
    pub line: String,
    /// Each variable the line reads and its value, which is never in the
    /// line itself.
    pub secrets: Vec<(String, Zeroizing<String>)>,
}

/// `line` with its slots turned into variables and its certificates written
/// in. `values` holds the secrets typed, by the name of their slot.
pub fn powershell(
    line: &str,
    values: &BTreeMap<String, Zeroizing<String>>,
    certificates: &BTreeMap<String, String>,
) -> Result<Script, String> {
    let mut out = Script::default();
    let open = SLOT.trim_end_matches('>');
    let mut rest = line;
    while let Some(at) = rest.find(open) {
        let (head, tail) = rest.split_at(at);
        let end = tail.find('>').ok_or("a secret's mark is not closed")?;
        let name = tail[open.len()..end].trim_start_matches(':').trim();
        let value = values
            .get(name)
            .ok_or("a secret it waits for was not typed")?;
        let variable = format!("PlanSecret{}", out.secrets.len() + 1);
        // In quotes, the variable stands for the whole of them.
        let quoted = head
            .chars()
            .next_back()
            .filter(|q| matches!(q, '"' | '\'') && tail[end + 1..].starts_with(*q));
        let (head, after) = match quoted {
            Some(_) => (&head[..head.len() - 1], &tail[end + 2..]),
            None => (head, &tail[end + 1..]),
        };
        out.line.push_str(head);
        let parameter = head
            .split_whitespace()
            .next_back()
            .unwrap_or_default()
            .trim_end_matches(':')
            .to_ascii_lowercase();
        if SECURE.contains(&parameter.as_str()) {
            out.line.push_str(&format!("${variable}"));
        } else {
            out.line.push_str(&format!(
                "([System.Net.NetworkCredential]::new('', ${variable}).Password)"
            ));
        }
        out.secrets.push((variable, value.clone()));
        rest = after;
    }
    out.line.push_str(rest);
    for (name, pem) in certificates {
        let mark = format!("<from:{name}>");
        for form in [format!("\"{mark}\""), format!("'{mark}'"), mark.clone()] {
            // Letters, digits, + / = and dashes: nothing in it ends the quotes.
            out.line = out
                .line
                .replace(&form, &format!("('{}')", pem.replace('\n', "'+[char]10+'")));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEM: &str = "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----";

    #[test]
    fn a_certificate_is_read_out_of_what_was_printed() {
        let printed = "Get-Content\r\n-----BEGIN CERTIFICATE-----\r\n  QUJD  \r\n-----END CERTIFICATE-----\r\ndone";
        assert_eq!(certificate_in(printed).as_deref(), Ok(PEM));
        let quoted =
            "csr \"-----BEGIN CERTIFICATE REQUEST-----\nQUJD\n-----END CERTIFICATE REQUEST-----\";";
        assert!(certificate_in(quoted)
            .unwrap()
            .starts_with("-----BEGIN CERTIFICATE REQUEST-----\nQUJD"));
        for bad in [
            "nothing here",
            "-----BEGIN CERTIFICATE-----\nQUJD",
            "-----BEGIN CERTIFICATE-----\nQUJD'; rm x\n-----END CERTIFICATE-----",
            "-----BEGIN RSA PRIVATE KEY-----\nQUJD\n-----END RSA PRIVATE KEY-----",
        ] {
            assert!(certificate_in(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_secret_is_a_variable_beside_the_line_and_never_in_it() {
        let typed = "not-a-real-secret";
        let values: BTreeMap<_, _> = [
            ("ldap".to_string(), Zeroizing::new(typed.to_string())),
            (String::new(), Zeroizing::new(typed.to_string())),
        ]
        .into();
        let none = BTreeMap::new();
        let s = powershell(
            "New-ADUser svc -AccountPassword <secret-typed-at-approval:ldap> -Enabled $true",
            &values,
            &none,
        )
        .unwrap();
        assert_eq!(
            s.line,
            "New-ADUser svc -AccountPassword $PlanSecret1 -Enabled $true"
        );
        assert_eq!(s.secrets.len(), 1);
        let s = powershell(
            "New-NpsRadiusClient -SharedSecret \"<secret-typed-at-approval>\"",
            &values,
            &none,
        )
        .unwrap();
        assert_eq!(s.line, "New-NpsRadiusClient -SharedSecret ([System.Net.NetworkCredential]::new('', $PlanSecret1).Password)");
        assert!(!s.line.contains(typed));
        assert!(powershell("x <secret-typed-at-approval:other>", &values, &none).is_err());
    }

    #[test]
    fn a_certificate_is_written_into_the_line_that_takes_it() {
        let certificates = [("csr".to_string(), PEM.to_string())].into();
        let s = powershell(
            "Set-Content C:\\pki\\fw.csr -Value \"<from:csr>\"",
            &BTreeMap::new(),
            &certificates,
        )
        .unwrap();
        assert_eq!(s.line, "Set-Content C:\\pki\\fw.csr -Value ('-----BEGIN CERTIFICATE-----'+[char]10+'QUJD'+[char]10+'-----END CERTIFICATE-----')");
    }
}
