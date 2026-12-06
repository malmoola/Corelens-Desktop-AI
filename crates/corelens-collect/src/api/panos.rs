//! PAN-OS XML API: `GET /api/?type=op&cmd=<xml>` with the key in the
//! `X-PAN-KEY` header. The operator gives an API key, or a username and
//! password that `type=keygen` turns into one for the run, sent as a
//! POST's form body; the key is kept in memory for the run only. Neither
//! is ever in a request's address, which the firewall's web server and
//! any proxy before it write down.
//! `cmd_xml` turns a CLI command into the element tree the API wants,
//! the way pan-python does: every word an element, a quoted word the text
//! of the one before it. Only `type=op` show commands are sent, never a
//! configuration or commit request.

use std::time::Instant;

use super::{ApiClient, ApiError, ApiOutcome};
use crate::tables::rows_from_xml;

/// `show routing route` → `<show><routing><route></route></routing></show>`;
/// `show interface all` → `<show><interface><all></all></interface></show>`;
/// `test routing fib-lookup virtual-router "default" ip "192.0.2.1"` → text inside the preceding elements.
pub fn cmd_xml(command: &str) -> String {
    let mut out = String::new();
    let mut open: Vec<String> = Vec::new();
    let mut words = command.split_whitespace().peekable();
    while let Some(w) = words.next() {
        if let Some(text) = w.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
            out.push_str(&escape(text));
            continue;
        }
        let tag = w.to_string();
        out.push('<');
        out.push_str(&tag);
        out.push('>');
        open.push(tag);
        // A following quoted word closes this element after its text; otherwise nest.
        if let Some(next) = words.peek() {
            if next.starts_with('"') {
                let text = words.next().unwrap().trim_matches('"');
                out.push_str(&escape(text));
                let t = open.pop().unwrap();
                out.push_str(&format!("</{t}>"));
            }
        }
    }
    while let Some(t) = open.pop() {
        out.push_str(&format!("</{t}>"));
    }
    out
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub async fn keygen(client: &ApiClient, user: &str, password: &str) -> Result<String, ApiError> {
    let resp = client
        .client
        .post(client.url("/api/"))
        .form(&[("type", "keygen"), ("user", user), ("password", password)])
        .send()
        .await
        .map_err(|e| super::transport(e, &client.pin))?;
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| ApiError::Body(e.without_url().to_string()))?;
    if status >= 400 {
        return Err(ApiError::Auth(format!("HTTP {status}")));
    }
    let doc = roxmltree::Document::parse(&text).map_err(|e| ApiError::Body(e.to_string()))?;
    doc.descendants()
        .find(|n| n.has_tag_name("key"))
        .and_then(|n| n.text())
        .map(str::to_string)
        .ok_or_else(|| ApiError::Auth("no key in the keygen answer".into()))
}

/// The catalog's commands the XML API is asked in a collection: those
/// whose reader gives the API's XML the keys it gives the CLI's text, so
/// their answers fill the same tables. Only `show` commands, which an op
/// request answers without changing anything.
pub fn api_commands(catalog: &corelens_catalog::Catalog) -> Vec<&corelens_catalog::Command> {
    catalog
        .commands
        .iter()
        .filter(|c| !c.cmd.contains('{') && c.cmd.split_whitespace().next() == Some("show"))
        .filter(|c| {
            c.parser
                .strip_prefix("reader:")
                .is_some_and(crate::readers::panos::reads_api_xml)
        })
        .collect()
}

/// The op request for a catalog command: the element tree the catalog
/// gives where the CLI's words are not it (`show vlan all` asks for the
/// VLAN `all`), else the words as elements.
pub fn op_xml_of(c: &corelens_catalog::Command) -> String {
    c.api
        .as_deref()
        .map(str::trim)
        .filter(|a| a.starts_with("<show>"))
        .map(str::to_string)
        .unwrap_or_else(|| cmd_xml(&c.cmd))
}

pub async fn op(
    client: &ApiClient,
    key: &str,
    command: &str,
    vsys: Option<&str>,
) -> Result<ApiOutcome, ApiError> {
    op_xml(client, key, &cmd_xml(command), vsys).await
}

/// One op request, its element tree already built.
pub async fn op_xml(
    client: &ApiClient,
    key: &str,
    cmd: &str,
    vsys: Option<&str>,
) -> Result<ApiOutcome, ApiError> {
    let started = Instant::now();
    let cmd = cmd.to_string();
    let mut query = vec![("type", "op".to_string()), ("cmd", cmd)];
    if let Some(v) = vsys {
        query.push(("vsys", v.to_string()));
    }
    let mut header = reqwest::header::HeaderValue::from_str(key)
        .map_err(|_| ApiError::Auth("the API key is not a header value".into()))?;
    header.set_sensitive(true);
    let resp = client
        .client
        .get(client.url("/api/"))
        .query(&query)
        .header("X-PAN-KEY", header)
        .send()
        .await
        .map_err(|e| super::transport(e, &client.pin))?;
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| ApiError::Body(e.without_url().to_string()))?;
    let ms = started.elapsed().as_millis() as u64;
    if status == 401 || status == 403 {
        return Err(ApiError::Auth(format!("HTTP {status}")));
    }
    if text.contains("status=\"error\"") || text.contains("status='error'") {
        return Ok(ApiOutcome {
            status: "unsupported".into(),
            raw: text,
            duration_ms: ms,
            error: Some("the API answered an error".into()),
            ..Default::default()
        });
    }
    if status >= 400 {
        return Err(ApiError::Status(status, text.chars().take(200).collect()));
    }
    let rows = rows_from_xml(&text).map_err(ApiError::Body)?;
    Ok(ApiOutcome {
        status: "ok".into(),
        rows,
        raw: text,
        duration_ms: ms,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_become_nested_elements_and_quoted_words_text() {
        assert_eq!(
            cmd_xml("show system info"),
            "<show><system><info></info></system></show>"
        );
        assert_eq!(
            cmd_xml("show interface all"),
            "<show><interface><all></all></interface></show>"
        );
        assert_eq!(
            cmd_xml(r#"test routing fib-lookup virtual-router "default" ip "192.0.2.1""#),
            "<test><routing><fib-lookup><virtual-router>default</virtual-router><ip>192.0.2.1</ip></fib-lookup></routing></test>"
        );
        assert_eq!(
            cmd_xml(r#"show vlan "a<b""#),
            "<show><vlan>a&lt;b</vlan></show>"
        );
    }

    /// The commands a collection asks over the API are show commands whose
    /// reader reads the API's XML as it reads the CLI's text.
    #[test]
    fn the_api_asks_only_show_commands_its_readers_read() {
        let catalogs = corelens_catalog::load_dir(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
        )
        .unwrap();
        let panos = catalogs.iter().find(|c| c.os == "panos").unwrap();
        let asked: Vec<(&str, String)> = api_commands(panos)
            .iter()
            .map(|c| (c.cmd.as_str(), op_xml_of(c)))
            .collect();
        for want in [
            "show vpn ike-sa",
            "show vpn gateway",
            "show vpn flow",
            "show vpn ipsec-sa",
            "show vpn tunnel",
            "show vlan all",
            "show routing protocol ospf neighbor",
            "show routing protocol bgp peer",
            "show routing interface",
        ] {
            assert!(
                asked.iter().any(|(c, _)| *c == want),
                "{want} is not asked: {asked:?}"
            );
        }
        assert!(
            asked
                .iter()
                .all(|(c, x)| c.starts_with("show ") && x.starts_with("<show>")),
            "{asked:?}"
        );
        assert!(asked
            .iter()
            .any(|(c, x)| *c == "show vlan all" && x == "<show><vlan>all</vlan></show>"));
        assert!(asked
            .iter()
            .any(|(c, x)| *c == "show vpn ike-sa"
                && x == "<show><vpn><ike-sa></ike-sa></vpn></show>"));
        // A command whose XML no reader maps, and a template's, are not asked.
        assert!(
            !asked.iter().any(|(c, _)| [
                "show routing fib",
                "show system info",
                "show config running"
            ]
            .contains(c)),
            "{asked:?}"
        );
    }
}
