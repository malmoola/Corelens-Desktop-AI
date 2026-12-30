//! The certificate an earlier step printed, for the step that takes it.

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

#[cfg(test)]
mod tests {
    use super::*;

    const PEM: &str = "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----";

    #[test]
    fn a_certificate_is_read_out_of_what_was_printed() {
        let printed = "show certificate\r\n-----BEGIN CERTIFICATE-----\r\n  QUJD  \r\n-----END CERTIFICATE-----\r\ndone";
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
}
