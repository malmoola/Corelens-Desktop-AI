//! A certificate's way through a PAN-OS firewall over its XML API: a key
//! and a signing request made on the firewall, the request read out, the
//! signed certificate put in under the same name, and the commit.
//!
//! The command line does none of the reading or the putting in: it takes
//! one line at a time, and a certificate is many. The private key is made
//! on the firewall and is never asked for: every export says
//! `include-key=no`.
//!
//! Met on a PA-220 with PAN-OS 10.2 (the request, its export).

use std::time::Duration;

use super::{ApiClient, ApiError};

/// A name as it may stand in a request: what PAN-OS takes for a certificate
/// and nothing that means something in XML or a form.
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 31
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A common name: letters, digits, spaces and what a host name holds.
pub fn is_common_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ' | '*'))
}

async fn sent(request: reqwest::RequestBuilder, client: &ApiClient) -> Result<String, ApiError> {
    let resp = request
        .send()
        .await
        .map_err(|e| super::transport(e, &client.pin))?;
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| ApiError::Body(e.without_url().to_string()))?;
    if matches!(status, 401 | 403) {
        return Err(ApiError::Auth(format!("HTTP {status}")));
    }
    if let Some(why) = refusal(&text) {
        return Err(ApiError::Body(why));
    }
    if status >= 400 {
        return Err(ApiError::Status(status, text.chars().take(200).collect()));
    }
    Ok(text)
}

/// What the firewall says is wrong, where its answer is an error.
fn refusal(text: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(text).ok()?;
    if doc.root_element().attribute("status") != Some("error") {
        return None;
    }
    let said: Vec<&str> = doc
        .descendants()
        .filter(|n| n.has_tag_name("line") || n.has_tag_name("msg"))
        .filter_map(|n| n.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    Some(if said.is_empty() {
        "the firewall refused it and did not say why".into()
    } else {
        said.join(" ")
    })
}

fn key_header(key: &str) -> Result<reqwest::header::HeaderValue, ApiError> {
    let mut h = reqwest::header::HeaderValue::from_str(key)
        .map_err(|_| ApiError::Auth("the API key is not a header value".into()))?;
    h.set_sensitive(true);
    Ok(h)
}

async fn form(client: &ApiClient, key: &str, fields: &[(&str, &str)]) -> Result<String, ApiError> {
    let r = client
        .client
        .post(client.url("/api/"))
        .header("X-PAN-KEY", key_header(key)?)
        .form(fields);
    sent(r, client).await
}

/// Makes a key pair and a signing request on the firewall, in the
/// configuration that is not committed yet.
pub async fn generate(
    client: &ApiClient,
    key: &str,
    name: &str,
    common_name: &str,
    ca: bool,
) -> Result<(), ApiError> {
    let cmd = format!(
        "<request><certificate><generate><certificate-name>{name}</certificate-name><name>{common_name}</name><algorithm><RSA><rsa-nbits>2048</rsa-nbits></RSA></algorithm><digest>sha256</digest>{}<signed-by>external</signed-by></generate></certificate></request>",
        if ca { "<ca>yes</ca>" } else { "" }
    );
    form(client, key, &[("type", "op"), ("cmd", &cmd)])
        .await
        .map(|_| ())
}

/// The signing request (`pkcs10`) or the certificate (`pem`) of that name,
/// never its key.
pub async fn export(
    client: &ApiClient,
    key: &str,
    name: &str,
    format: &str,
) -> Result<String, ApiError> {
    form(
        client,
        key,
        &[
            ("type", "export"),
            ("category", "certificate"),
            ("certificate-name", name),
            ("format", format),
            ("include-key", "no"),
        ],
    )
    .await
}

const BOUNDARY: &str = "corelens-7d1f0c2e9b5a4e38";

/// The body of an upload of one certificate.
fn upload(pem: &str) -> String {
    format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"certificate.pem\"\r\nContent-Type: application/x-pem-file\r\n\r\n{pem}\r\n--{BOUNDARY}--\r\n"
    )
}

/// Puts a signed certificate in under `name`, beside the key that is there.
pub async fn import(client: &ApiClient, key: &str, name: &str, pem: &str) -> Result<(), ApiError> {
    let r = client
        .client
        .post(client.url("/api/"))
        .query(&[
            ("type", "import"),
            ("category", "certificate"),
            ("certificate-name", name),
            ("format", "pem"),
        ])
        .header("X-PAN-KEY", key_header(key)?)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(upload(pem));
    sent(r, client).await.map(|_| ())
}

/// Whether a certificate of that name is there, committed or not. A request
/// under a name in use would replace what is there without a word.
pub async fn exists(client: &ApiClient, key: &str, name: &str) -> Result<bool, ApiError> {
    let xpath = format!("/config/shared/certificate/entry[@name='{name}']/common-name");
    let text = form(
        client,
        key,
        &[("type", "config"), ("action", "get"), ("xpath", &xpath)],
    )
    .await?;
    found(&text)
}

fn found(text: &str) -> Result<bool, ApiError> {
    let unread = || ApiError::Body("the firewall's list of certificates could not be read".into());
    let doc = roxmltree::Document::parse(text).map_err(|_| unread())?;
    let result = doc
        .descendants()
        .find(|n| n.has_tag_name("result"))
        .ok_or_else(unread)?;
    Ok(result.children().any(|c| c.is_element()))
}

/// One change waiting for a commit: whose it is and what it touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub owner: String,
    pub xpath: String,
}

const TABLE: &str = "/config/shared/certificate";

impl Waiting {
    /// Whether it is `admin`'s and names the certificate `name` itself.
    pub fn names(&self, admin: &str, name: &str) -> bool {
        self.owner == admin && self.xpath == format!("{TABLE}/entry[@name='{name}']")
    }

    /// Whether it is `admin`'s and of the certificate `name` alone. The
    /// firewall lists the certificates' own table beside the entry; the
    /// table by itself does not say which certificate it is of.
    pub fn is_of(&self, admin: &str, name: &str) -> bool {
        self.names(admin, name) || (self.owner == admin && self.xpath == TABLE)
    }
}

/// The changes waiting for a commit. A list that cannot be read is an
/// error, never an empty one.
pub async fn waiting(client: &ApiClient, key: &str) -> Result<Vec<Waiting>, ApiError> {
    let text = form(
        client,
        key,
        &[
            ("type", "op"),
            (
                "cmd",
                "<show><config><list><changes></changes></list></config></show>",
            ),
        ],
    )
    .await?;
    changes(&text)
}

fn changes(text: &str) -> Result<Vec<Waiting>, ApiError> {
    let unread =
        || ApiError::Body("the firewall's list of waiting changes could not be read".into());
    let doc = roxmltree::Document::parse(text).map_err(|_| unread())?;
    let result = doc
        .descendants()
        .find(|n| n.has_tag_name("result"))
        .ok_or_else(unread)?;
    let of = |n: &roxmltree::Node, tag: &str| {
        n.children()
            .find(|c| c.has_tag_name(tag))
            .and_then(|c| c.text())
            .map(|t| t.trim().to_string())
            .unwrap_or_default()
    };
    Ok(result
        .descendants()
        .filter(|n| n.has_tag_name("entry"))
        .map(|n| Waiting {
            owner: of(&n, "owner"),
            xpath: of(&n, "xpath"),
        })
        .collect())
}

/// A name as it stands in the XML of a request.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Drops what this administrator changed and has not committed.
pub async fn revert(client: &ApiClient, key: &str, admin: &str) -> Result<(), ApiError> {
    let admin = escaped(admin);
    let cmd = format!("<revert><config><partial><admin><member>{admin}</member></admin></partial></config></revert>");
    form(client, key, &[("type", "op"), ("cmd", &cmd)])
        .await
        .map(|_| ())
}

/// Commits what this administrator changed and waits for the job, up to
/// `limit`. What the job says is given back.
pub async fn commit(
    client: &ApiClient,
    key: &str,
    admin: &str,
    description: &str,
    limit: Duration,
) -> Result<String, ApiError> {
    let said: String = description
        .chars()
        .filter(|c| c.is_ascii() && !matches!(c, '<' | '>' | '&'))
        .take(200)
        .collect();
    let admin = escaped(admin);
    let cmd = format!("<commit><partial><admin><member>{admin}</member></admin></partial><description>{said}</description></commit>");
    let answer = form(
        client,
        key,
        &[("type", "commit"), ("action", "partial"), ("cmd", &cmd)],
    )
    .await?;
    let job = text_of(&answer, "job").filter(|j| j.chars().all(|c| c.is_ascii_digit()));
    let Some(job) = job else {
        return Err(ApiError::Body(
            text_of(&answer, "msg").unwrap_or_else(|| "the firewall started no commit".into()),
        ));
    };
    let ask = format!("<show><jobs><id>{job}</id></jobs></show>");
    let until = tokio::time::Instant::now() + limit;
    loop {
        tokio::time::sleep(Duration::from_secs(10)).await;
        // Its management plane is slow while it commits: an answer that
        // does not come is asked for again.
        if let Ok(text) = form(client, key, &[("type", "op"), ("cmd", &ask)]).await {
            if text_of(&text, "status").as_deref() == Some("FIN") {
                let result = text_of(&text, "result").unwrap_or_default();
                let lines = lines_of(&text);
                return if result == "OK" {
                    Ok(format!("Commit job {job}: OK. {lines}"))
                } else {
                    Err(ApiError::Body(format!(
                        "commit job {job}: {result}. {lines}"
                    )))
                };
            }
        }
        if tokio::time::Instant::now() > until {
            return Err(ApiError::Body(format!("commit job {job} had not ended after {} minutes; look at it on the firewall, under Tasks", limit.as_secs() / 60)));
        }
    }
}

/// The text of the first `tag` that has any, below the job's own entry where
/// there is one.
fn text_of(xml: &str, tag: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let from = doc
        .descendants()
        .find(|n| n.has_tag_name("job") && n.children().any(|c| c.is_element()))
        .unwrap_or_else(|| doc.root_element());
    from.descendants()
        .filter(|n| n.has_tag_name(tag))
        .filter_map(|n| n.text())
        .map(|t| t.trim().to_string())
        .find(|t| !t.is_empty())
}

fn lines_of(xml: &str) -> String {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return String::new();
    };
    doc.descendants()
        .filter(|n| n.has_tag_name("line"))
        .filter_map(|n| n.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_holds_nothing_that_means_something_to_the_firewall() {
        assert!(is_name("Fwd-Trust_1.a"));
        for no in ["", "-x", "a b", "a<b", "a&b", "x/y", &"n".repeat(32)] {
            assert!(!is_name(no), "{no}");
        }
        assert!(is_common_name("Example Forward Trust CA"));
        assert!(!is_common_name("x</name>"));
        assert!(!is_common_name(" "));
    }

    #[test]
    fn an_answer_is_read_as_the_firewall_gives_it() {
        let refused = "<response status=\"error\"><msg><line>Failed to prepare CSR x for export</line></msg></response>";
        assert_eq!(
            refusal(refused).as_deref(),
            Some("Failed to prepare CSR x for export")
        );
        assert_eq!(refusal("-----BEGIN CERTIFICATE REQUEST-----"), None);
        // As a PA-220 with PAN-OS 10.2 lists a request that waits.
        let one = |xpath: &str, owner: &str| {
            format!("<entry><xpath>{xpath}</xpath><owner>{owner}</owner><action> EDIT</action><component-type>shared</component-type></entry>")
        };
        let list = |entries: &str| {
            format!("<response status=\"success\"><result><journal>{entries}</journal></result></response>")
        };
        let table = one("/config/shared/certificate", "netadmin");
        let entry = one(
            "/config/shared/certificate/entry[@name=&#39;Fwd&#39;]",
            "netadmin",
        );
        let of = |entries: &str, name: &str| {
            changes(&list(entries))
                .unwrap()
                .iter()
                .all(|w| w.is_of("netadmin", name))
        };
        assert!(of(&format!("{table}{entry}"), "Fwd"));
        assert!(!of(&format!("{table}{entry}"), "Other"));
        assert!(!of(
            &format!("{entry}{}", one("/config/shared/x", "netadmin")),
            "Fwd"
        ));
        assert!(!of(
            &format!("{entry}{}", one("/config/shared/certificate", "other")),
            "Fwd"
        ));
        // An entry that does not say what it is of is nobody's certificate.
        assert!(!of("<entry><owner>netadmin</owner></entry>", "Fwd"));
        assert_eq!(
            changes("<response status=\"success\"><result></result></response>").unwrap(),
            []
        );
        for unread in ["", "busy", "<response status=\"success\"/>"] {
            assert!(changes(unread).is_err(), "{unread}");
            assert!(found(unread).is_err(), "{unread}");
        }
        assert!(found("<response status=\"success\" code=\"19\"><result count=\"1\"><common-name>x</common-name></result></response>").unwrap());
        assert!(!found("<response status=\"success\" code=\"7\"><result/></response>").unwrap());
        assert_eq!(escaped("a<b>&c"), "a&lt;b&gt;&amp;c");
        assert_eq!(
            text_of(
                "<response status=\"success\"><result><msg><line>Commit job enqueued with jobid 7</line></msg><job>7</job></result></response>",
                "job"
            )
            .as_deref(),
            Some("7")
        );
        let done = "<response status=\"success\"><result><job><id>7</id><status>FIN</status><result>OK</result><details><line>Configuration committed successfully</line></details></job></result></response>";
        assert_eq!(text_of(done, "status").as_deref(), Some("FIN"));
        assert_eq!(text_of(done, "result").as_deref(), Some("OK"));
        assert!(lines_of(done).contains("committed successfully"));
    }
}
