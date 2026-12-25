//! Asking the publisher's update address for a newer Corelens, and
//! installing one.
//!
//! Nothing here runs unless asked. The page sends `check_for_update` when
//! the **Check for updates** button in Settings is pressed, or at start when
//! **Check automatically when Corelens starts** is on — and that setting is
//! off until somebody switches it on. A check is one GET of `latest.json`
//! from the publisher's update address (`updates.ritajit.com`); it carries this machine's
//! address and the updater's User-Agent, and nothing about the operator, the
//! projects or the estate. An update is downloaded from where that manifest
//! says: the installers are assets of a repository that is not open to the
//! public, and the build carries a read-only pass for it, shown to that
//! repository and to no other address ([`pass_for`]). The download is
//! refused unless its minisign signature verifies against the public key
//! compiled into this build (`plugins.updater.pubkey` in tauri.conf.json),
//! so a tampered download is never installed.
//!
//! The plugin's own JavaScript API is not used: the page's messages pass the
//! isolation frame, whose table knows these two argument-less commands and
//! refuses `plugin:updater|…` like every other plugin call.

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::Emitter;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

type CmdResult<T> = Result<T, String>;

/// The release a check found, kept for the install that may follow so the
/// manifest is not fetched twice and what the page showed is what is
/// installed.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

/// What a check found.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    /// The version running now.
    pub current: String,
    /// The newer release, when there is one.
    pub available: Option<Available>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Available {
    pub version: String,
    /// The release's notes, as the manifest carried them.
    pub notes: Option<String>,
    /// When it was published, as an ISO date and time.
    pub date: Option<String>,
}

/// Progress of a download, for the page's bar.
#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// How long a check or a download may wait on the network before it is
/// called off. A machine on a customer's network often has no route out,
/// and the button should say so rather than hang.
pub(crate) const NETWORK_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a download may go without anything arriving before it is
/// called off. Not a limit on the whole download: an installer is large
/// and a slow line is a working one, so only silence is timed.
pub(crate) const DOWNLOAD_STALL: Duration = Duration::from_secs(60);

/// The waits no request of the updater's may exceed: `connect` to reach
/// the host, and `stall` with nothing arriving once it is reached, counted
/// again from each piece that does arrive.
///
/// The check has a limit on the whole request as well. The download cannot
/// have one, and without these a connection that goes silent part way (the
/// network changed, a firewall dropped the flow without a word) is waited
/// on for ever: no error, and a progress bar that never moves again.
pub(crate) fn never_left_waiting(
    client: reqwest::ClientBuilder,
    connect: Duration,
    stall: Duration,
) -> reqwest::ClientBuilder {
    client.connect_timeout(connect).read_timeout(stall)
}

/// The host a check asks, as the messages name it. The address itself is
/// `plugins.updater.endpoints` in tauri.conf.json, and a test holds the two
/// together.
pub(crate) const HOST: &str = "updates.ritajit.com";

/// Where a release's installers are kept: the assets of a repository that
/// only the publisher, and a copy of the application showing its pass, can
/// read.
const INSTALLERS: &str =
    "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/";

/// The pass this build carries for downloading an installer: read-only,
/// for that one repository, put in when the release was built. A build
/// made without one has none, and its copies are updated by hand. Never
/// logged, never shown, never sent anywhere but there.
fn pass() -> Option<&'static str> {
    option_env!("CORELENS_UPDATE_TOKEN")
        .map(str::trim)
        .filter(|p| !p.is_empty())
}

/// The header that shows the pass, for a download of one of the
/// installers and for no other address. The manifest says where an
/// installer is, and a manifest that named another host, another
/// repository or anything but an asset is not handed the pass.
fn pass_for(download: &tauri::Url, pass: Option<&str>) -> Option<reqwest::header::HeaderValue> {
    // The address as parsed: the host in lower case, no way up out of the
    // path left in it.
    let asset = download.as_str().strip_prefix(INSTALLERS)?;
    if asset.is_empty() || !asset.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut shown = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", pass?)).ok()?;
    shown.set_sensitive(true);
    Some(shown)
}

/// Shows the pass for the download of `update`, when that download is one
/// of the installers. What asks the update address carries no pass: it is
/// put on the release found there, for its download alone.
pub(crate) fn show_pass(update: &mut Update) {
    if let Some(shown) = pass_for(&update.download_url, pass()) {
        update.headers.insert(reqwest::header::AUTHORIZATION, shown);
    }
}

/// Asks the update address whether a newer release exists. Sends exactly one request.
#[tauri::command(async)]
pub async fn check_for_update(
    app: AppHandle,
    pending: State<'_, Pending>,
) -> CmdResult<UpdateCheck> {
    crate::policy::permit_update_check()?;
    let current = env!("CARGO_PKG_VERSION").to_string();
    // The release a check finds is downloaded with the client configured
    // here: the plugin hands this on to the download, which the limit on
    // the whole request is not.
    //
    // Nothing is done to the window before the installer has started. The
    // plugin's own step there hides every window first, and on Windows the
    // installer starts only once an administrator has approved it: a
    // refusal would then be said in a window nobody can see, with the
    // application still running out of sight. The process ends the moment
    // the installer has started, and the window with it.
    let updater = app
        .updater_builder()
        .timeout(NETWORK_TIMEOUT)
        .on_before_exit(|| {})
        .configure_client(|client| never_left_waiting(client, NETWORK_TIMEOUT, DOWNLOAD_STALL))
        .build()
        .map_err(explain)?;
    let found = updater.check().await.map_err(explain)?;
    let available = found.as_ref().map(|u| Available {
        version: u.version.clone(),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
        // As the manifest wrote it (RFC 3339), rather than re-spelt.
        date: u.raw_json["pub_date"].as_str().map(str::to_string),
    });
    *pending
        .0
        .lock()
        .map_err(|_| "the update's state was poisoned")? = found;
    Ok(UpdateCheck { current, available })
}

/// Why an update that had arrived was not installed.
const KEPT_OPEN: &str =
    "The project's changes could not be saved and Corelens was kept open. Save or export the project, then install the update again.";

/// Downloads the release the last check found, verifies its signature,
/// runs the installer and restarts. On Windows the installer itself closes
/// the app; elsewhere the app relaunches once the bundle is replaced.
#[tauri::command(async)]
pub async fn install_update(app: AppHandle, pending: State<'_, Pending>) -> CmdResult<()> {
    crate::policy::permit_update_check()?;
    let mut update = pending
        .0
        .lock()
        .map_err(|_| "the update's state was poisoned")?
        .clone()
        .ok_or("Check for updates first; there is nothing waiting to be installed.")?;
    // The check itself carried no pass: it is shown for the download only.
    show_pass(&mut update);
    let window = app.clone();
    let mut downloaded = 0u64;
    let installer = update
        .download(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = window.emit("corelens://update", Progress { downloaded, total });
            },
            || {},
        )
        .await
        .map_err(explain_install)?;
    // Work goes on while the release arrives. What is not saved by now is
    // saved before the installer ends the process, or the person says.
    if !crate::leaving::may_leave(&app, crate::leaving::Why::Update).await {
        return Err(KEPT_OPEN.into());
    }
    update.install(installer).map_err(explain_install)?;
    // Windows never gets here: the installer took over and exited the
    // process. macOS and Linux have the new files in place and need the
    // new process.
    app.restart();
}

/// What went wrong installing a release the check had found. The update
/// address was reached by then: a download that does not arrive is the
/// installers' host not being reached, and is said so, not as the update
/// address being out of reach.
pub fn explain_install(e: tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error as E;
    match e {
        // Called off by this side: the host was not reached in time, or
        // the download went quiet part way.
        E::Reqwest(err) if err.is_timeout() => {
            "The update's download was called off: the connection went quiet and nothing more arrived. Check the connection and try again. The installers are fetched from GitHub: api.github.com, which hands the download on to a host under githubusercontent.com.".into()
        }
        E::Reqwest(err) => format!(
            "The update could not be downloaded: {}. The installers are fetched from GitHub: api.github.com, which hands the download on to a host under githubusercontent.com. If this network does not let both through, ask the publisher for the installer.",
            why_not(&err)
        ),
        other => explain(other),
    }
}

/// Why a request got no answer that can be used, as the end of a sentence.
/// The library's own words, which name the whole address and say nothing a
/// person can act on, go to the app's log.
pub(crate) fn why_not(e: &reqwest::Error) -> &'static str {
    crate::ai::provider::log_failed("updates", e);
    if e.is_timeout() {
        "it did not answer in time"
    } else if crate::ai::provider::certificate_refused(e) {
        "it answered, but its certificate was not accepted by this computer"
    } else if e.is_body() || e.is_decode() {
        "its answer broke off or could not be read"
    } else {
        "nothing answered"
    }
}

/// The update address asked and no answer had of it, in one sentence and
/// what to do about it.
pub(crate) fn not_reached(host: &str, e: &reqwest::Error) -> String {
    match why_not(e) {
        "nothing answered" => {
            format!("{host} could not be reached. Check this computer's connection and try again.")
        }
        why => format!(
            "{host} could not be read: {why}. Check this computer's connection and try again."
        ),
    }
}

/// The plugin's errors, in words a person at the button can act on.
pub fn explain(e: tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error as E;
    match e {
        E::Reqwest(err) => not_reached(HOST, &err),
        // The manifest was read and the installer was not given: this copy
        // has no pass, or its pass has ended.
        E::Network(why) if why.starts_with("Download request failed") => format!(
            "The update could not be downloaded ({}). This copy may not be let in to fetch updates any more: ask the publisher for the installer.",
            why.trim_start_matches("Download request failed with status: ")
        ),
        E::Network(why) => format!("{HOST} could not be reached: {why}"),
        E::ReleaseNotFound => format!("{HOST} has no release manifest to read yet, so there is nothing to compare against."),
        E::TargetNotFound(target) => format!("The newest release has no build for this platform ({target})."),
        E::TargetsNotFound(targets) => format!("The newest release has no build for this platform ({}).", targets.join(", ")),
        E::Minisign(_) | E::SignatureUtf8(_) => {
            "The download's signature does not match Corelens's key, so it was not installed.".into()
        }
        E::Io(err) => format!("The update could not be written to disk: {err}"),
        E::AuthenticationFailed => "The installer was not allowed to run; it needs an administrator's approval.".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_updater::Error as E;

    #[test]
    fn a_network_failure_names_the_host_it_could_not_reach() {
        assert_eq!(
            explain(E::Network("connection refused".into())),
            "updates.ritajit.com could not be reached: connection refused"
        );
    }

    /// With no network, the button's answer is one sentence in plain words:
    /// not the library's, which named the manifest's whole address.
    #[tokio::test]
    async fn an_address_that_cannot_be_reached_is_said_in_plain_words() {
        // Nobody listens on this port any more.
        let gone = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}/latest.json", listener.local_addr().unwrap())
        };
        let ask = || async {
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .get(&gone)
                .send()
                .await
                .unwrap_err()
        };
        let said = explain(E::Reqwest(ask().await));
        assert_eq!(
            said,
            "updates.ritajit.com could not be reached. Check this computer's connection and try again."
        );
        let install = explain_install(E::Reqwest(ask().await));
        assert!(
            install.starts_with("The update could not be downloaded: nothing answered."),
            "{install}"
        );
        assert!(!install.contains("error sending request"), "{install}");
    }

    #[test]
    fn a_failed_install_is_explained_as_an_install_and_keeps_what_a_check_would_say() {
        // What is not about the download itself reads as it does for a check.
        assert_eq!(
            explain_install(E::ReleaseNotFound),
            explain(E::ReleaseNotFound)
        );
        let refused = explain_install(E::Network(
            "Download request failed with status: 403 Forbidden".into(),
        ));
        assert!(
            refused.starts_with("The update could not be downloaded (403 Forbidden)."),
            "{refused}"
        );
        assert!(!refused.contains("could not be reached"), "{refused}");
    }

    #[test]
    fn a_download_that_is_refused_says_to_ask_the_publisher() {
        let said = explain(E::Network(
            "Download request failed with status: 404 Not Found".into(),
        ));
        assert!(
            said.starts_with("The update could not be downloaded (404 Not Found)."),
            "{said}"
        );
        assert!(
            said.contains("ask the publisher for the installer"),
            "{said}"
        );
        assert!(
            !said.contains("could not be reached"),
            "the address was reached; it is the installer that was not given: {said}"
        );
    }

    /// A server on this machine that answers one request with a body of
    /// `pieces` pieces sent `gap` apart. `then_silent` makes it promise one
    /// piece more than it sends: the line is then left open with nothing
    /// arriving, as a flow dropped part way leaves it, until the returned
    /// sender is dropped.
    fn a_host_sending(
        pieces: usize,
        gap: Duration,
        then_silent: bool,
    ) -> (String, std::sync::mpsc::Sender<()>) {
        use std::io::{Read, Write};
        const PIECE: [u8; 1024] = [b'x'; 1024];
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (open, until_done) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let Ok((mut line, _)) = listener.accept() else {
                return;
            };
            let mut asked = Vec::new();
            let mut buf = [0u8; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                match line.read(&mut buf) {
                    Ok(n) if n > 0 => asked.extend_from_slice(&buf[..n]),
                    _ => return,
                }
            }
            let promised = PIECE.len() * (pieces + usize::from(then_silent));
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {promised}\r\n\r\n"
            );
            if line.write_all(head.as_bytes()).is_err() {
                return;
            }
            for _ in 0..pieces {
                if line.write_all(&PIECE).and_then(|_| line.flush()).is_err() {
                    return;
                }
                std::thread::sleep(gap);
            }
            // Nothing more is said, and the line is not closed.
            let _ = until_done.recv();
        });
        (format!("http://{address}/installer"), open)
    }

    /// Downloads as the plugin does: one request, then the body piece by
    /// piece. Gives the number of bytes that arrived.
    async fn download(client: &reqwest::Client, address: &str) -> Result<usize, reqwest::Error> {
        let mut response = client.get(address).send().await?;
        let mut arrived = 0;
        while let Some(piece) = response.chunk().await? {
            arrived += piece.len();
        }
        Ok(arrived)
    }

    fn client(stall: Duration) -> reqwest::Client {
        never_left_waiting(
            reqwest::Client::builder().no_proxy(),
            Duration::from_secs(30),
            stall,
        )
        .build()
        .unwrap()
    }

    /// A download whose connection goes silent part way ends, with an
    /// error the person is told in words; it is not waited on for ever.
    #[tokio::test]
    async fn a_download_that_goes_silent_is_called_off_and_says_so() {
        let (address, _open) = a_host_sending(3, Duration::ZERO, true);
        let client = client(Duration::from_millis(300));
        // Far longer than the silence allowed, on however busy a machine:
        // reached only when nothing calls the download off at all.
        let ended = tokio::time::timeout(Duration::from_secs(30), download(&client, &address))
            .await
            .expect("a download with nothing arriving was still being waited on");
        let err = ended.expect_err("the body never arrived in full");
        assert!(err.is_timeout(), "{err:?}");
        let said = explain_install(E::Reqwest(err));
        assert!(
            said.starts_with("The update's download was called off: the connection went quiet"),
            "{said}"
        );
        assert!(said.contains("try again"), "{said}");
        assert!(!said.contains("could not be reached"), "{said}");
    }

    /// Only silence is timed. A download that takes longer than the
    /// silence allowed, with pieces arriving all the while, is a slow line
    /// and is let finish.
    #[tokio::test]
    async fn a_slow_download_that_keeps_arriving_is_let_finish() {
        let stall = Duration::from_secs(2);
        let (pieces, gap) = (15, Duration::from_millis(150));
        assert!(
            gap * pieces > stall,
            "longer in all than the silence allowed"
        );
        let (address, _open) = a_host_sending(pieces as usize, gap, false);
        let began = std::time::Instant::now();
        let arrived = download(&client(stall), &address)
            .await
            .expect("a slow download is not called off");
        assert_eq!(arrived, pieces as usize * 1024);
        assert!(began.elapsed() > stall, "{:?}", began.elapsed());
    }

    /// The check's client carries the waits to the download, and the
    /// release it found is given no limit on the whole download, which
    /// would cut a slow one off.
    #[test]
    fn the_download_is_given_the_waits_and_no_limit_on_the_whole() {
        let source = include_str!("updater.rs");
        let body = |head: &str| {
            let rest = &source[source.find(head).expect(head)..];
            &rest[..rest.find("\n}\n").expect("the end of the command")]
        };
        let check = body("pub async fn check_for_update(\n    app: AppHandle");
        assert!(
            check.contains(
                ".configure_client(|client| never_left_waiting(client, NETWORK_TIMEOUT, DOWNLOAD_STALL))"
            ),
            "{check}"
        );
        let install = body("pub async fn install_update(app: AppHandle");
        assert!(!install.contains("timeout"), "{install}");
        // Long enough for a line that only hesitates.
        assert!(DOWNLOAD_STALL >= Duration::from_secs(30));
    }

    /// The window is not hidden before the installer is known to have
    /// started: the release a check finds is installed with the updater
    /// built here, and its step before the installer does nothing. A
    /// refused approval is then said in a window that can be seen.
    #[test]
    fn nothing_is_hidden_before_the_installer_has_started() {
        let source = include_str!("updater.rs");
        let rest = &source[source
            .find("pub async fn check_for_update(\n    app: AppHandle")
            .expect("the check")..];
        let check = &rest[..rest.find("\n}\n").expect("the end of the command")];
        assert!(check.contains(".on_before_exit(|| {})"), "{check}");
        // The install uses what the check kept, and builds no updater of
        // its own that would hide the window again.
        let rest = &source[source
            .find("pub async fn install_update(app: AppHandle")
            .expect("the install")..];
        let install = &rest[..rest.find("\n}\n").expect("the end of the command")];
        assert!(!install.contains("updater_builder"), "{install}");
        assert!(!install.contains("cleanup_before_exit"), "{install}");
    }

    #[test]
    fn the_pass_is_shown_to_the_installers_and_to_nothing_else() {
        let pass = Some("FIXTURE-pass-not-a-token");
        let at = |address: &str| pass_for(&tauri::Url::parse(address).unwrap(), pass);
        let shown = at("https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/123456").expect("an installer");
        assert_eq!(shown.to_str().unwrap(), "Bearer FIXTURE-pass-not-a-token");
        assert!(
            shown.is_sensitive(),
            "never printed by anything that prints a request"
        );
        // The host however it is spelt, and its usual port, are the same place.
        assert!(at("https://API.GitHub.com:443/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1").is_some());
        for elsewhere in [
            // Another host, and one that only begins like it.
            "https://updates.ritajit.com/corelens-desktop-ai/installer.exe",
            "https://api.github.com.example.test/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1",
            "https://example.test/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1",
            // Not over TLS, or to another port.
            "http://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1",
            "https://api.github.com:8443/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1",
            // A name in front of the host.
            "https://someone@api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1",
            // Another repository, also by climbing out of this one.
            "https://api.github.com/repos/someone/else/releases/assets/1",
            "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/../../../../someone/else/releases/assets/1",
            // Not an asset: nothing, a name, a question after it, a part after it.
            "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/",
            "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/latest",
            "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1?to=elsewhere",
            "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1/extra",
            "https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers",
        ] {
            assert!(at(elsewhere).is_none(), "the pass was shown to {elsewhere}");
        }
    }

    #[test]
    fn a_build_without_a_pass_shows_none() {
        let installer = tauri::Url::parse("https://api.github.com/repos/Ritaj-LLC/corelens-desktop-ai-installers/releases/assets/1").unwrap();
        assert!(pass_for(&installer, None).is_none());
        // A pass that is not a header's worth of text is not sent in pieces.
        assert!(pass_for(&installer, Some("two\nlines")).is_none());
    }

    #[test]
    fn no_manifest_yet_is_said_as_nothing_to_compare_against() {
        assert!(explain(E::ReleaseNotFound).contains("nothing to compare against"));
    }

    #[test]
    fn a_missing_platform_build_names_the_platform() {
        assert_eq!(
            explain(E::TargetNotFound("linux-x86_64".into())),
            "The newest release has no build for this platform (linux-x86_64)."
        );
        assert!(explain(E::TargetsNotFound(vec![
            "darwin-aarch64".into(),
            "darwin-universal".into()
        ]))
        .contains("darwin-aarch64, darwin-universal"));
    }

    #[test]
    fn a_bad_signature_says_the_download_was_not_installed() {
        assert!(explain(E::SignatureUtf8("not base64".into())).contains("was not installed"));
    }

    #[test]
    fn what_a_check_found_serialises_for_the_page() {
        let found = UpdateCheck {
            current: "2.9.0".into(),
            available: Some(Available {
                version: "2.9.1".into(),
                notes: Some("Fixes.".into()),
                date: None,
            }),
        };
        let json = serde_json::to_value(&found).unwrap();
        assert_eq!(json["current"], "2.9.0");
        assert_eq!(json["available"]["version"], "2.9.1");
        assert_eq!(json["available"]["notes"], "Fixes.");
        assert!(json["available"]["date"].is_null());
        let none = UpdateCheck {
            current: "2.9.0".into(),
            available: None,
        };
        assert!(serde_json::to_value(&none).unwrap()["available"].is_null());
    }

    /// Every TLS client in the app — the HTTPS probe, the Meraki client,
    /// the API collectors, and the updater's own — builds on rustls, which
    /// picks its crypto provider from crate features when exactly one is
    /// enabled and panics at first use when two are. The updater plugin's
    /// default features turn on `ring` beside the workspace's aws-lc-rs,
    /// which is how that happened once; this fails if it happens again.
    #[test]
    fn the_app_has_exactly_one_tls_crypto_provider() {
        let built = std::panic::catch_unwind(rustls::ClientConfig::builder);
        assert!(
            built.is_ok(),
            "rustls could not pick a process-level crypto provider"
        );
        let provider =
            rustls::crypto::CryptoProvider::get_default().expect("a default provider is installed");
        assert_eq!(
            provider.key_provider.fips(),
            rustls::crypto::aws_lc_rs::default_provider()
                .key_provider
                .fips()
        );
    }

    /// The build's own configuration: one endpoint, at the publisher's
    /// update address and the host the messages name, over TLS; a public key that is a
    /// minisign key; and no updater artifacts unless the CI overlay asks,
    /// so a build without the signing secret still bundles.
    #[test]
    fn the_configuration_points_at_the_publishers_update_address_over_tls() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json parses");
        let updater = &conf["plugins"]["updater"];
        let endpoints = updater["endpoints"].as_array().expect("endpoints");
        assert_eq!(endpoints.len(), 1, "one place to ask, and only one");
        let endpoint = endpoints[0].as_str().unwrap();
        assert_eq!(
            endpoint,
            format!("https://{HOST}/corelens-desktop-ai/latest.json")
        );
        assert!(updater["dangerousInsecureTransportProtocol"].is_null());
        assert!(updater["dangerousAcceptInvalidCerts"].is_null());
        let pubkey = updater["pubkey"].as_str().expect("pubkey");
        let decoded = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD
                .decode(pubkey)
                .expect("the public key is base64")
        };
        let text = String::from_utf8(decoded).expect("a minisign public key is text");
        assert!(
            text.starts_with("untrusted comment: minisign public key"),
            "{text}"
        );
        // Corelens Desktop's key: a release signed for that product must not
        // install over this one.
        assert!(!text.contains("78E1306250CE07AF"), "{text}");
        assert!(conf["bundle"]["createUpdaterArtifacts"].is_null());
        let overlay: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.updater.conf.json"))
                .expect("the overlay parses");
        assert_eq!(overlay["bundle"]["createUpdaterArtifacts"], true);
        assert_eq!(
            overlay.as_object().unwrap().len(),
            2,
            "the overlay changes nothing but the bundle flag"
        );
    }
}
