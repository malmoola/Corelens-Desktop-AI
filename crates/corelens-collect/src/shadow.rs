//! Session shadowing: one device collected through one session engine,
//! then the same commands sent again through the other, one session after
//! the other, and each reply compared.
//!
//! A shadow run is asked for per run and is off otherwise. It costs every
//! device a second login. The second session opens only after the first has
//! closed, so a device never has both at once; it uses the login the first
//! session was accepted with, and no other, so a refused login is never
//! tried twice. It sends only what the first session sent and the
//! allowlist passed (every command goes through `guarded_run`), and never
//! the fingerprint pass again.
//!
//! **What is kept is a locator, never the reply.** A difference is the
//! command, its context, which part of the reply differs (`status`,
//! `text`, `rows`, `error`, `contexts`), the line or row number, and a keyed
//! hash of each side's line. The hash is HMAC-SHA256 under a key that is
//! not kept beside it, taken over the line after `scrub::scrub`, so a short
//! line cannot be guessed back from the store and a secret on a
//! configuration line is not hashed at all. A difference that lies only
//! inside a secret therefore shows as two equal hashes.
//!
//! Texts that differ only in lines shaped like the session's prompt are no
//! difference: the sidecar takes every such line out of a reply, as
//! scrapli does, where the Rust session engine, knowing the prompt it saw,
//! takes out only the one at the end.

use hmac::{Hmac, Mac};
use serde::Serialize;
use serde_json::Value;
use sha2::Sha256;

use corelens_catalog::Catalog;

use crate::run::{
    is_server_kind, open_by_policy, session_went, settle, sidecar_parser, CommandOutcome,
    DeviceRun, RunOptions, Target,
};
use crate::rust_session::{prompt_pattern, text, Patterns};
use crate::scrub::scrub;
use crate::session::{guarded_run, CollectorSession};
use crate::sidecar::{Auth, SidecarError};

/// What a locator holds where one side has no line at all.
pub const ABSENT: &str = "absent";

/// The key a run's locators are hashed under. Never written down beside
/// them.
#[derive(Clone)]
pub struct ShadowKey([u8; 32]);

impl ShadowKey {
    pub fn new(bytes: [u8; 32]) -> ShadowKey {
        ShadowKey(bytes)
    }

    /// The keyed hash of `text` after its secrets are scrubbed, as hex.
    pub fn hash(&self, text: &str) -> String {
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(&self.0).expect("HMAC takes a key of any length");
        mac.update(scrub(text).as_bytes());
        mac.finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn hash_of(&self, text: Option<&str>) -> String {
        text.map(|t| self.hash(t))
            .unwrap_or_else(|| ABSENT.to_string())
    }
}

impl std::fmt::Debug for ShadowKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShadowKey(..)")
    }
}

/// Where the two engines' replies first differ for one command. Holds no
/// reply text.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Locator {
    /// The command as it was sent.
    pub cmd: String,
    /// The VDOM, context or vsys it was sent in, if any.
    pub context: Option<String>,
    /// `status`, `text`, `rows`, `error` or `contexts`.
    pub part: String,
    /// The line of the reply (`text`) or the row (`rows`), from 1; 0 for
    /// a part that has no lines.
    pub line: u32,
    /// The keyed hash of the first engine's side, or [`ABSENT`].
    pub primary: String,
    /// The keyed hash of the second engine's side, or [`ABSENT`].
    pub shadow: String,
}

/// One device's shadow: which engine collected it and which repeated it,
/// how many commands were compared, and where they differed.
#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct DeviceShadow {
    pub host: String,
    pub os: String,
    pub primary: String,
    pub shadow: String,
    pub compared: usize,
    pub mismatches: Vec<Locator>,
    /// Why the second session ended before every command was compared: a
    /// status word (`auth`, `host_key`, `timeout`, `connection`, `engine`,
    /// …), never a message, which could quote the device.
    pub failure: Option<String>,
}

/// The first place two outcomes of one command differ, as a locator.
pub fn compare(
    cmd: &str,
    context: Option<&str>,
    primary: &CommandOutcome,
    shadow: &CommandOutcome,
    key: &ShadowKey,
) -> Option<Locator> {
    let at = |part: &str, line: usize, a: Option<&str>, b: Option<&str>| Locator {
        cmd: cmd.to_string(),
        context: context.map(str::to_string),
        part: part.to_string(),
        line: line as u32,
        primary: key.hash_of(a),
        shadow: key.hash_of(b),
    };
    if primary.status != shadow.status {
        return Some(at("status", 0, Some(&primary.status), Some(&shadow.status)));
    }
    let (a, b): (Vec<&str>, Vec<&str>) =
        (primary.raw.lines().collect(), shadow.raw.lines().collect());
    for i in 0..a.len().max(b.len()) {
        if a.get(i) != b.get(i) {
            return Some(at("text", i + 1, a.get(i).copied(), b.get(i).copied()));
        }
    }
    if primary.rows != shadow.rows {
        let row = |rows: &[Value], i: usize| rows.get(i).map(Value::to_string);
        let i = (0..primary.rows.len().max(shadow.rows.len()))
            .find(|&i| primary.rows.get(i) != shadow.rows.get(i))
            .unwrap_or(0);
        return Some(at(
            "rows",
            i + 1,
            row(&primary.rows, i).as_deref(),
            row(&shadow.rows, i).as_deref(),
        ));
    }
    if primary.error != shadow.error {
        return Some(at(
            "error",
            0,
            primary.error.as_deref(),
            shadow.error.as_deref(),
        ));
    }
    None
}

/// Whether a step of the first session was sent to the device at all: a
/// step refused last time, or one whose context could not be entered, was
/// not, and is not sent again.
fn was_sent(outcome: &CommandOutcome) -> bool {
    match outcome.status.as_str() {
        "skipped" => false,
        "unsupported" => outcome.error.as_deref() != Some("context not entered"),
        _ => !matches!(outcome.engine.as_deref(), Some("snmp") | Some("api")),
    }
}

/// Send `primary`'s commands again through `conn` — the other engine — in
/// one session opened as `primary`'s was, and compare each reply. `conn`
/// must open its sessions on the other engine; the caller decides that.
/// Only a device whose first session collected is repeated.
pub async fn replay<S: CollectorSession>(
    conn: &mut S,
    catalogs: &[Catalog],
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
    primary: &DeviceRun,
    key: &ShadowKey,
) -> DeviceShadow {
    let mut out = DeviceShadow {
        host: target.host.clone(),
        os: primary.os.clone().unwrap_or_default(),
        ..Default::default()
    };
    let Some(catalog) = primary
        .os
        .as_deref()
        .and_then(|os| catalogs.iter().find(|c| c.os == os))
    else {
        out.failure = Some("unrecognised".into());
        return out;
    };
    if primary.failure.is_some() {
        out.failure = Some("not collected".into());
        return out;
    }
    let session = format!("shadow-{}", target.host);
    // The session the first one opened: the form the device answered as,
    // or the one the hint named when it was opened from a hint.
    let (session_os, spec) = match (primary.version_text.is_empty(), &target.os_hint) {
        (true, Some(hint)) => catalog.session_spec_as(hint),
        _ => catalog.session_spec_for(&primary.version_text),
    };
    // The key the first session was shown is the one this one must be shown.
    let known = primary
        .host_key
        .clone()
        .or_else(|| target.known_host_key.clone());
    let mut scratch = DeviceRun {
        host: target.host.clone(),
        ..Default::default()
    };
    let opened = match open_by_policy(
        conn,
        &session,
        target,
        &session_os,
        auth,
        &spec,
        options,
        known.as_deref(),
        &mut scratch,
    )
    .await
    {
        Ok(r) => r,
        Err(_) => {
            out.failure = Some("engine".into());
            return out;
        }
    };
    if opened.status != "ok" {
        out.failure = Some(opened.status.clone());
        return out;
    }
    let contexts: Vec<String> = opened
        .extra
        .get("contexts")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if contexts != primary.contexts {
        out.mismatches.push(Locator {
            cmd: String::new(),
            context: None,
            part: "contexts".into(),
            line: 0,
            primary: key.hash(&primary.contexts.join("\n")),
            shadow: key.hash(&contexts.join("\n")),
        });
    }
    let has_contexts = catalog.session.contexts.is_some() && !primary.contexts.is_empty();
    let kind = primary
        .context_kind
        .clone()
        .unwrap_or_else(|| "context".into());
    let prompt = Patterns::default().get("mi", &prompt_pattern(&spec)).ok();
    let mut current: Option<String> = None;
    let mut gone = false;
    for result in primary.results.iter().filter(|r| was_sent(&r.outcome)) {
        let step = &result.step;
        let wanted: Option<String> = match (&step.context, &step.scope) {
            (Some((k, name)), _) if k != "vrf" && k != "instance" && !is_server_kind(k) => {
                Some(name.clone())
            }
            (_, Some(scope)) if scope == "global" && has_contexts => Some("global".into()),
            _ => None,
        };
        if wanted != current {
            if has_contexts || wanted.is_none() {
                match conn.switch(&session, &kind, wanted.as_deref()).await {
                    Ok(r) if r.status == "ok" => {}
                    Ok(r) => {
                        out.compared += 1;
                        out.mismatches.push(Locator {
                            cmd: step.cmd.clone(),
                            context: wanted.clone(),
                            part: "status".into(),
                            line: 0,
                            primary: key.hash("ok"),
                            shadow: key.hash(&r.status),
                        });
                        continue;
                    }
                    Err(e) => {
                        out.failure = Some("engine".into());
                        gone = matches!(e, SidecarError::Timeout(_) | SidecarError::Closed);
                        break;
                    }
                }
            }
            current = wanted;
        }
        let also: Vec<String> = catalog
            .commands
            .iter()
            .find(|c| c.id == step.id)
            .map(|c| c.also.clone())
            .unwrap_or_default();
        let parser = sidecar_parser(step, catalog, options);
        let reply = match guarded_run(
            conn,
            &session,
            &step.cmd,
            &parser,
            &also,
            u64::from(step.timeout) * 1000,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                out.failure = Some("engine".into());
                gone = matches!(e, SidecarError::Timeout(_) | SidecarError::Closed);
                break;
            }
        };
        // A timed-out command took the session with it (unless the engine
        // found it still answering), as does a connection the engine found
        // dead.
        let timed_out = reply.status == "timeout";
        let gone_with = session_went(&reply);
        let mut outcome: CommandOutcome = reply.into();
        if !gone_with {
            settle(&mut outcome, step, catalog, &also, options);
        }
        if step.parser == "raw" || step.feeds.iter().any(|t| t == "raw_config") {
            outcome.raw = scrub(&outcome.raw);
        }
        if let Some(p) = &prompt {
            let (first, second) = (&result.outcome.raw, &outcome.raw);
            if text::same_but_for_prompt_lines(first, second, p)
                || text::same_but_for_prompt_lines(second, first, p)
            {
                outcome.raw = first.clone();
            }
        }
        out.compared += 1;
        if let Some(found) = compare(
            &step.cmd,
            current.as_deref(),
            &result.outcome,
            &outcome,
            key,
        ) {
            out.mismatches.push(found);
        }
        if gone_with {
            // The command took the session with it, as it would a
            // collection's: nothing after it is asked of a session that is gone.
            out.failure = Some(if timed_out { "timeout" } else { "connection" }.into());
            return out;
        }
    }
    if gone {
        return out;
    }
    if current.is_some() && has_contexts {
        let _ = conn.switch(&session, &kind, None).await;
    }
    let _ = conn.close(&session).await;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> ShadowKey {
        ShadowKey::new([n; 32])
    }

    fn ok(raw: &str) -> CommandOutcome {
        CommandOutcome {
            status: "ok".into(),
            raw: raw.into(),
            ..Default::default()
        }
    }

    /// The same reply is no difference; a line that differs is found at its
    /// line, with each side as a keyed hash and never as text.
    #[test]
    fn a_differing_line_is_located_and_hashed_never_quoted() {
        let k = key(7);
        assert_eq!(
            compare("show version", None, &ok("A\nB\n"), &ok("A\nB\n"), &k),
            None
        );
        let found = compare(
            "show version",
            None,
            &ok("Hostname SW-FAKE\nuptime 3 weeks\n"),
            &ok("Hostname SW-FAKE\nuptime 4 weeks\n"),
            &k,
        )
        .expect("a difference");
        assert_eq!(
            (found.cmd.as_str(), found.part.as_str(), found.line),
            ("show version", "text", 2)
        );
        assert_eq!(found.primary, k.hash("uptime 3 weeks"));
        assert_eq!(found.shadow, k.hash("uptime 4 weeks"));
        assert_ne!(found.primary, found.shadow);
        let kept = serde_json::to_string(&found).unwrap();
        for text in ["uptime", "weeks", "Hostname", "SW-FAKE"] {
            assert!(!kept.contains(text), "{text} is in {kept}");
        }
        // A line one side does not have at all.
        let shorter = compare("show version", None, &ok("A\nB\nC"), &ok("A\nB"), &k).unwrap();
        assert_eq!((shorter.line, shorter.shadow.as_str()), (3, ABSENT));
    }

    /// The hash is keyed: another key gives another hash of the same line,
    /// so the store alone does not let a short line be guessed back.
    #[test]
    fn the_hash_is_keyed() {
        assert_ne!(key(1).hash("enable"), key(2).hash("enable"));
        assert_eq!(key(1).hash("enable"), key(1).hash("enable"));
        assert_eq!(key(1).hash("x").len(), 64);
    }

    /// A secret on a configuration line is scrubbed before it is hashed:
    /// two secrets on the same line give the same hash.
    #[test]
    fn a_secret_is_scrubbed_before_it_is_hashed() {
        let k = key(3);
        assert_eq!(
            k.hash("username admin secret 0 not-a-real-password"),
            k.hash("username admin secret 0 another-fake-secret")
        );
    }

    /// The status before the text; the rows when the text agrees; the
    /// error last.
    #[test]
    fn status_text_rows_and_error_are_compared_in_that_order() {
        let k = key(4);
        let timeout = CommandOutcome {
            status: "timeout".into(),
            ..Default::default()
        };
        let s = compare("show clock", None, &ok("x"), &timeout, &k).unwrap();
        assert_eq!((s.part.as_str(), s.line), ("status", 0));
        let mut a = ok("same");
        let mut b = ok("same");
        a.rows = vec![
            serde_json::json!({"vlan": "10"}),
            serde_json::json!({"vlan": "20"}),
        ];
        b.rows = vec![
            serde_json::json!({"vlan": "10"}),
            serde_json::json!({"vlan": "30"}),
        ];
        let r = compare("show interfaces trunk", Some("root"), &a, &b, &k).unwrap();
        assert_eq!(
            (r.part.as_str(), r.line, r.context.as_deref()),
            ("rows", 2, Some("root"))
        );
        assert!(!serde_json::to_string(&r).unwrap().contains("vlan"));
        let mut e1 = ok("same");
        let mut e2 = ok("same");
        e1.error = Some("x".into());
        e2.error = Some("y".into());
        assert_eq!(compare("c", None, &e1, &e2, &k).unwrap().part, "error");
    }

    /// What a locator holds survives the secret scrubber unchanged: a
    /// command, a part, a number and two hashes.
    #[test]
    fn a_locator_passes_the_scrubber_unchanged() {
        let k = key(5);
        let found = compare(
            "show running-config",
            None,
            &ok("hostname A\nsnmp-server community fake-community RO\n"),
            &ok("hostname A\nsnmp-server community other-fake RO\n"),
            &k,
        )
        .unwrap();
        let kept = serde_json::to_string(&found).unwrap();
        assert_eq!(scrub(&kept), kept);
        assert!(!kept.contains("fake-community") && !kept.contains("other-fake"));
    }

    /// Steps the first session never sent are not sent again.
    #[test]
    fn only_what_was_sent_is_sent_again() {
        assert!(was_sent(&ok("x")));
        assert!(was_sent(&CommandOutcome {
            status: "unsupported".into(),
            error: Some("Invalid input".into()),
            ..Default::default()
        }));
        assert!(!was_sent(&CommandOutcome {
            status: "unsupported".into(),
            error: Some("context not entered".into()),
            ..Default::default()
        }));
        assert!(!was_sent(&CommandOutcome {
            status: "skipped".into(),
            ..Default::default()
        }));
        assert!(!was_sent(&CommandOutcome {
            status: "ok".into(),
            engine: Some("snmp".into()),
            ..Default::default()
        }));
    }

    /// The second engine as a device whose connection dies under the
    /// second command: the first answers, the second says the connection
    /// was lost and took the session with it, and the session is gone for
    /// anything asked after it.
    struct DiesOnSecond {
        asked: Vec<String>,
    }

    impl CollectorSession for DiesOnSecond {
        async fn open(
            &mut self,
            session: &str,
            _host: &str,
            _port: u16,
            _os: &str,
            _auth: &Auth,
            _spec: &Value,
            _connect_ms: u64,
            _auth_ms: u64,
            _known: Option<&str>,
            _transport: &str,
            _via: &[crate::run::ViaHop],
        ) -> Result<crate::sidecar::Reply, SidecarError> {
            Ok(crate::sidecar::Reply {
                status: "ok".into(),
                session: Some(session.into()),
                ..Default::default()
            })
        }
        async fn run(
            &mut self,
            _session: &str,
            cmd: &crate::session::Allowed,
            _parser: &str,
            _also: &[String],
            _timeout_ms: u64,
        ) -> Result<crate::sidecar::Reply, SidecarError> {
            self.asked.push(cmd.as_str().to_string());
            let mut reply = crate::sidecar::Reply {
                status: "error".into(),
                error: Some("no such session".into()),
                ..Default::default()
            };
            match self.asked.len() {
                1 => {
                    reply.status = "ok".into();
                    reply.error = None;
                    reply.raw = "x".into();
                }
                2 => {
                    reply.error = Some("connection lost: 192.0.2.10 closed the session".into());
                    reply
                        .extra
                        .insert("session_closed".into(), Value::Bool(true));
                }
                _ => {}
            }
            Ok(reply)
        }
        async fn switch(
            &mut self,
            _session: &str,
            _kind: &str,
            _name: Option<&str>,
        ) -> Result<crate::sidecar::Reply, SidecarError> {
            Ok(crate::sidecar::Reply {
                status: "ok".into(),
                ..Default::default()
            })
        }
        async fn close(&mut self, _session: &str) -> Result<crate::sidecar::Reply, SidecarError> {
            Ok(crate::sidecar::Reply {
                status: "ok".into(),
                ..Default::default()
            })
        }
        async fn quit(self) {}
    }

    /// The second engine as a device that answers each command with the
    /// next of `raws`.
    struct Answers {
        raws: Vec<&'static str>,
    }

    impl CollectorSession for Answers {
        async fn open(
            &mut self,
            session: &str,
            _host: &str,
            _port: u16,
            _os: &str,
            _auth: &Auth,
            _spec: &Value,
            _connect_ms: u64,
            _auth_ms: u64,
            _known: Option<&str>,
            _transport: &str,
            _via: &[crate::run::ViaHop],
        ) -> Result<crate::sidecar::Reply, SidecarError> {
            Ok(crate::sidecar::Reply {
                status: "ok".into(),
                session: Some(session.into()),
                ..Default::default()
            })
        }
        async fn run(
            &mut self,
            _session: &str,
            _cmd: &crate::session::Allowed,
            _parser: &str,
            _also: &[String],
            _timeout_ms: u64,
        ) -> Result<crate::sidecar::Reply, SidecarError> {
            Ok(crate::sidecar::Reply {
                status: "ok".into(),
                raw: self.raws.remove(0).into(),
                ..Default::default()
            })
        }
        async fn switch(
            &mut self,
            _session: &str,
            _kind: &str,
            _name: Option<&str>,
        ) -> Result<crate::sidecar::Reply, SidecarError> {
            Ok(crate::sidecar::Reply {
                status: "ok".into(),
                ..Default::default()
            })
        }
        async fn close(&mut self, _session: &str) -> Result<crate::sidecar::Reply, SidecarError> {
            Ok(crate::sidecar::Reply {
                status: "ok".into(),
                ..Default::default()
            })
        }
        async fn quit(self) {}
    }

    fn catalogs() -> Vec<Catalog> {
        corelens_catalog::load_dir(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/catalog"
        )))
        .unwrap()
    }

    fn step(cmd: &str, raw: &str) -> crate::run::StepResult {
        crate::run::StepResult {
            step: corelens_catalog::Step {
                id: cmd.replace(' ', "_"),
                cmd: cmd.into(),
                gate: "always".into(),
                because: Vec::new(),
                parser: "none".into(),
                feeds: Vec::new(),
                weight: corelens_catalog::Weight::Light,
                timeout: 30,
                verified: corelens_catalog::Verified::Lab,
                context: None,
                scope: None,
            },
            outcome: ok(raw),
        }
    }

    fn ios_target() -> Target {
        Target {
            host: "192.0.2.10".into(),
            port: 22,
            os_hint: Some("cisco_ios".into()),
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        }
    }

    fn reader() -> Auth {
        Auth {
            username: "reader".into(),
            password: "not-a-real-password".into(),
            enable: None,
            private_key: None,
        }
    }

    /// The sidecar takes every line shaped like the session's prompt out of
    /// a reply; the Rust engine, knowing its prompt, takes out only the one
    /// at the end. A reply that differs only so is no difference, whichever
    /// engine went first; one that differs in any other line still is.
    #[tokio::test]
    async fn lines_shaped_like_the_prompt_are_no_difference_between_the_engines() {
        let by_sidecar = "banner motd ^C\n\n^C\nend";
        let by_rust = "banner motd ^C\ncore-1#\n^C\nend";
        for (first, second) in [(by_sidecar, by_rust), (by_rust, by_sidecar)] {
            let primary = DeviceRun {
                host: "192.0.2.10".into(),
                os: Some("cisco_ios".into()),
                results: vec![
                    step("show running-config", first),
                    step("show clock", "12:00"),
                ],
                ..Default::default()
            };
            let mut engine = Answers {
                raws: vec![second, "12:01"],
            };
            let out = replay(
                &mut engine,
                &catalogs(),
                &ios_target(),
                &reader(),
                &RunOptions::default(),
                &primary,
                &key(10),
            )
            .await;
            assert_eq!(out.compared, 2);
            assert_eq!(
                out.mismatches
                    .iter()
                    .map(|m| (m.cmd.as_str(), m.part.as_str()))
                    .collect::<Vec<_>>(),
                [("show clock", "text")]
            );
        }
    }

    /// A connection the second engine found dead ends the comparison as a
    /// timeout does: nothing after it is asked of the session it took
    /// with it, and the end is said as a lost connection, not counted as a
    /// difference on every command left.
    #[tokio::test]
    async fn a_lost_connection_ends_the_comparison_as_a_timeout_does() {
        let catalogs = corelens_catalog::load_dir(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/catalog"
        )))
        .unwrap();
        let step = |cmd: &str| crate::run::StepResult {
            step: corelens_catalog::Step {
                id: cmd.replace(' ', "_"),
                cmd: cmd.into(),
                gate: "always".into(),
                because: Vec::new(),
                parser: "none".into(),
                feeds: Vec::new(),
                weight: corelens_catalog::Weight::Light,
                timeout: 30,
                verified: corelens_catalog::Verified::Lab,
                context: None,
                scope: None,
            },
            outcome: ok("x"),
        };
        let primary = DeviceRun {
            host: "192.0.2.10".into(),
            os: Some("cisco_ios".into()),
            results: [
                "show version",
                "show clock",
                "show vlan brief",
                "show ip arp",
            ]
            .into_iter()
            .map(step)
            .collect(),
            ..Default::default()
        };
        let target = Target {
            host: "192.0.2.10".into(),
            port: 22,
            os_hint: Some("cisco_ios".into()),
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        };
        let auth = Auth {
            username: "reader".into(),
            password: "not-a-real-password".into(),
            enable: None,
            private_key: None,
        };
        let mut engine = DiesOnSecond { asked: Vec::new() };
        let out = replay(
            &mut engine,
            &catalogs,
            &target,
            &auth,
            &RunOptions::default(),
            &primary,
            &key(9),
        )
        .await;
        assert_eq!(engine.asked, ["show version", "show clock"]);
        assert_eq!(out.compared, 2);
        assert_eq!(out.mismatches.len(), 1, "{:?}", out.mismatches);
        assert_eq!(out.failure.as_deref(), Some("connection"));
    }
}
