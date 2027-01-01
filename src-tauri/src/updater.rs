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
//! says: the installers are public files, release assets on GitHub, fetched
//! as anybody could fetch them. The build holds no credential of any kind
//! and the download carries none. What makes a download safe to install is
//! its signature and not where it came from: it is refused unless its
//! minisign signature verifies against the public key compiled into this
//! build (`plugins.updater.pubkey` in tauri.conf.json), so a tampered
//! download, or one from an address the manifest should not have named, is
//! never installed. The signature also names the version it was made for,
//! and has to (`requireSignedVersion`): the manifest is not signed, so an
//! older release offered under a newer number is refused as well.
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
    /// A newer release that has no build for this platform yet: nothing
    /// to install, and no failure either.
    pub not_here: Option<NotHere>,
}

/// A newer release published without a build for the platform this copy
/// runs on.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotHere {
    /// Its version, where the release said one.
    pub version: Option<String>,
    /// This platform, as a person calls it.
    pub platform: String,
}

/// The platform this copy runs on, as the page names it.
const PLATFORM: &str = if cfg!(target_os = "windows") {
    "Windows"
} else if cfg!(target_os = "macos") {
    "macOS"
} else {
    "Linux"
};

/// Whether a check ended because the newest release, which is newer than
/// this copy, names no build for this platform. That is how a release
/// published for some platforms only reads from one of the others.
fn no_build_for_this_platform(e: &tauri_plugin_updater::Error) -> bool {
    use tauri_plugin_updater::Error as E;
    matches!(e, E::TargetNotFound(_) | E::TargetsNotFound(_))
}

/// The newest release's version where it is newer than this copy, kept
/// while the check compares the two.
type Newer = std::sync::Arc<Mutex<Option<String>>>;

/// Whether `release` is newer than `current`, as the updater decides it
/// by itself; a newer one's version is kept in `newer`.
fn is_newer(current: &semver::Version, release: &semver::Version, newer: &Newer) -> bool {
    let is = release > current;
    if is {
        if let Ok(mut kept) = newer.lock() {
            *kept = Some(release.to_string());
        }
    }
    is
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
const NETWORK_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a download may go without anything arriving before it is
/// called off. Not a limit on the whole download: an installer is large
/// and a slow line is a working one, so only silence is timed.
const DOWNLOAD_STALL: Duration = Duration::from_secs(60);

/// The waits no request of the updater's may exceed: `connect` to reach
/// the host, and `stall` with nothing arriving once it is reached, counted
/// again from each piece that does arrive.
///
/// The check has a limit on the whole request as well. The download cannot
/// have one, and without these a connection that goes silent part way (the
/// network changed, a firewall dropped the flow without a word) is waited
/// on for ever: no error, and a progress bar that never moves again.
fn never_left_waiting(
    client: reqwest::ClientBuilder,
    connect: Duration,
    stall: Duration,
) -> reqwest::ClientBuilder {
    client.connect_timeout(connect).read_timeout(stall)
}

/// The host a check asks, as the messages name it. The address itself is
/// `plugins.updater.endpoints` in tauri.conf.json, and a test holds the two
/// together.
const HOST: &str = "updates.ritajit.com";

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
    let newer = Newer::default();
    let seen = newer.clone();
    let updater = app
        .updater_builder()
        .timeout(NETWORK_TIMEOUT)
        .on_before_exit(|| {})
        .configure_client(|client| {
            // No redirect leaves TLS, for the check or for the download.
            never_left_waiting(client, NETWORK_TIMEOUT, DOWNLOAD_STALL).https_only(true)
        })
        .version_comparator(move |current, release| is_newer(&current, &release.version, &seen))
        .build()
        .map_err(explain)?;
    let found = match updater.check().await {
        Ok(found) => found,
        // A newer release with no build for this platform is not a failed
        // check: there is nothing to install yet, and that is said.
        Err(e) if no_build_for_this_platform(&e) => {
            *pending
                .0
                .lock()
                .map_err(|_| "the update's state was poisoned")? = None;
            return Ok(UpdateCheck {
                current,
                available: None,
                not_here: Some(NotHere {
                    version: newer.lock().ok().and_then(|v| v.clone()),
                    platform: PLATFORM.into(),
                }),
            });
        }
        Err(e) => return Err(explain(e)),
    };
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
    Ok(UpdateCheck {
        current,
        available,
        not_here: None,
    })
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
    let update = pending
        .0
        .lock()
        .map_err(|_| "the update's state was poisoned")?
        .clone()
        .ok_or("Check for updates first; there is nothing waiting to be installed.")?;
    // The download is a public file: the request carries no credential,
    // and the signature decides whether what arrived is installed.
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
            "The update's download was called off: the connection went quiet and nothing more arrived. Check the connection and try again. The installers are fetched from GitHub: github.com, which hands the download on to a host under githubusercontent.com.".into()
        }
        E::Reqwest(err) => format!(
            "The update could not be downloaded: {}. The installers are fetched from GitHub: github.com, which hands the download on to a host under githubusercontent.com. If this network does not let both through, ask the publisher for the installer.",
            why_not(&err)
        ),
        other => explain(other),
    }
}

/// Why a request got no answer that can be used, as the end of a sentence.
/// The library's own words, which name the whole address and say nothing a
/// person can act on, go to the app's log.
fn why_not(e: &reqwest::Error) -> &'static str {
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
fn not_reached(host: &str, e: &reqwest::Error) -> String {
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
        // The manifest was read and the installer was not given: the file
        // is not where the manifest says, or something on the way refused.
        E::Network(why) if why.starts_with("Download request failed") => format!(
            "The update could not be downloaded ({}). The installer is a public file on GitHub: github.com, which hands the download on to a host under githubusercontent.com. If this network filters what leaves it, that answer may be its own; try again later, or ask the publisher for the installer.",
            why.trim_start_matches("Download request failed with status: ")
        ),
        E::Network(why) => format!("{HOST} could not be reached: {why}"),
        E::ReleaseNotFound => format!("{HOST} has no release manifest to read yet, so there is nothing to compare against."),
        E::TargetNotFound(target) => format!("The newest release has no build for this platform ({target})."),
        E::TargetsNotFound(targets) => format!("The newest release has no build for this platform ({}).", targets.join(", ")),
        E::Minisign(_) | E::SignatureUtf8(_) => {
            "The download's signature does not match Corelens's key, so it was not installed.".into()
        }
        E::SignedVersionMismatch { signed, announced } => format!(
            "{HOST} offered version {announced}, but the download is signed as version {signed}, so it was not installed."
        ),
        E::MissingSignedVersion => {
            "The download's signature does not say which version it is, so it was not installed.".into()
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
        // The hosts a firewall has to let through are named, and nothing
        // speaks of this copy being let in or not: the file is public.
        assert!(
            said.contains(
                "GitHub: github.com, which hands the download on to a host under githubusercontent"
            ),
            "{said}"
        );
        assert!(!said.contains("api."), "{said}");
        assert!(!said.contains("let in"), "{said}");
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
                "never_left_waiting(client, NETWORK_TIMEOUT, DOWNLOAD_STALL).https_only(true)"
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

    /// The build holds no credential for downloading an update and sends
    /// none: nothing here reads one from the build's environment, and no
    /// request of the update check or the install is given an
    /// `Authorization` header.
    #[test]
    fn no_credential_is_compiled_in_and_no_request_carries_one() {
        // Spelt in pieces, so this test does not find itself.
        let compiled_in = [
            ["option", "_env!("].concat(),
            ["std::", "env::var"].concat(),
            ["env!(\"", "CORELENS"].concat(),
        ];
        let header = ["AUTHOR", "IZATION"].concat();
        let bearer = ["Bear", "er "].concat();
        let set_by_hand = [".head", "ers"].concat();
        let secret_word = ["tok", "en"].concat();
        for (name, source) in [("updater.rs", include_str!("updater.rs"))] {
            for never in compiled_in.iter().chain([&header, &bearer, &set_by_hand]) {
                assert!(!source.contains(never.as_str()), "{name} has {never}");
            }
            assert!(
                !source.to_lowercase().contains(&secret_word),
                "{name} names one"
            );
        }
    }

    /// What a key made for these tests and then thrown away signed as
    /// version 1.0.0.
    const SIGNED: &[u8] = b"not an installer: the update tests read this";
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDQwNTg4M0YwQTUyQ0Q2ODkKUldTSjFpeWw4SU5ZUUFmRHZUMVBia2dGYUtISmk4cys0bWpwZTdaRVk0enFXTWRRK0thcEVVSXQK";
    const SIGNED_AS_1_0_0: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTSjFpeWw4SU5ZUUVMRXhYK095T2FVOUtIa2dLc0ZTNm5vWTVlTms0OU5RZkhqSVpPSE0vOGZ2VTJBRWVhbm1EMjVYeE14dnBnNVJJeFd5YldiQnJsZ2NXU3hXQVFaVFFZPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4NzgxMTA5CWZpbGU6b2xkCXZlcnNpb246MS4wLjAKZGVvd1IrWjBaM29HazhrM3grcVRZbjhuelpQOFZRNHFnZlJnQm1MRHQ0akZkbEt4cFVWbHN0VUVjZWFQTHpGVWdLamxFWE5xWG9MVHVJQ2JvdnJtQVE9PQo=";

    /// What a check finds where the update address serves `manifest`, under
    /// the configuration that ships but for the key.
    async fn checked(manifest: serde_json::Value) -> Option<Update> {
        let mut conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let mut ours = conf["plugins"]["updater"].take();
        ours["pubkey"] = TEST_KEY.into();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context
            .config_mut()
            .plugins
            .0
            .insert("updater".into(), ours);
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/latest.json", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut line, _) = listener.accept().unwrap();
            let _ = line.read(&mut [0u8; 4096]);
            let body = manifest.to_string();
            let _ = write!(
                line,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        });
        let seen = Newer::default();
        app.updater_builder()
            .target("test")
            .executable_path("nowhere/app")
            .no_proxy()
            .version_comparator(move |_, release| {
                is_newer(&semver::Version::new(1, 5, 0), &release.version, &seen)
            })
            .endpoints(vec![address.parse().unwrap()])
            .unwrap()
            .build()
            .unwrap()
            .check()
            .await
            .unwrap()
    }

    fn offering(version: &str, signature: &str) -> serde_json::Value {
        serde_json::json!({
            "version": version,
            "platforms": { "test": {
                "url": "https://updates.invalid/setup.exe",
                "signature": signature,
            } }
        })
    }

    /// The manifest is not signed, so whoever can change it can offer an
    /// older release, with a hole since closed, under a new number. Its
    /// signature is a good one; the version it was signed for gives it away.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_older_release_offered_under_a_newer_number_is_not_installed() {
        let update = checked(offering("9.0.0", SIGNED_AS_1_0_0))
            .await
            .expect("offered as newer");
        let said = explain_install(update.verify(SIGNED).unwrap_err());
        assert!(
            said.contains("offered version 9.0.0") && said.contains("signed as version 1.0.0"),
            "{said}"
        );
        // Offered under its own number it is older than this copy.
        assert!(checked(offering("1.0.0", SIGNED_AS_1_0_0)).await.is_none());
        assert!(checked(offering("1.5.0", SIGNED_AS_1_0_0)).await.is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_download_changed_after_it_was_signed_is_not_installed() {
        let update = checked(offering("9.0.0", SIGNED_AS_1_0_0)).await.unwrap();
        let mut changed = SIGNED.to_vec();
        changed[0] ^= 1;
        for bytes in [changed.as_slice(), b""] {
            let said = explain_install(update.verify(bytes).unwrap_err());
            assert!(said.contains("does not match Corelens's key"), "{said}");
        }
        for signature in ["", "bm90IGEgc2lnbmF0dXJl"] {
            let update = checked(offering("9.0.0", signature)).await.unwrap();
            assert!(update.verify(SIGNED).is_err(), "{signature:?}");
        }
    }

    /// Neither request leaves TLS, whatever address the manifest or a
    /// redirect names: nothing is even dialled.
    #[tokio::test]
    async fn no_update_request_is_made_without_tls() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let client =
            never_left_waiting(reqwest::Client::builder(), NETWORK_TIMEOUT, DOWNLOAD_STALL)
                .https_only(true)
                .build()
                .unwrap();
        let address = format!("http://{}/setup.exe", listener.local_addr().unwrap());
        assert!(client.get(address).send().await.is_err());
        assert!(listener.accept().is_err(), "a connection was made");
    }

    /// A download is installed only when its signature verifies against
    /// the key in the build's configuration: the key is there, and nothing
    /// in the application's source or configuration asks the plugin to do
    /// without the check or to take a key from anywhere else.
    #[test]
    fn the_signature_check_is_never_switched_off() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json parses");
        let pubkey = conf["plugins"]["updater"]["pubkey"]
            .as_str()
            .expect("pubkey");
        assert!(pubkey.trim().len() > 40, "the public key is empty");
        let skip = ["danger", "ous"].concat();
        let other_key = [".pub", "key("].concat();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        let mut folders = vec![src];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("the source folder") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    files.push(path);
                }
            }
        }
        assert!(files.len() > 20, "the source was not found");
        for path in files {
            let text = std::fs::read_to_string(&path).expect("a source file");
            assert!(
                !text.contains(&other_key),
                "{} gives the updater another key",
                path.display()
            );
        }
        for (name, text) in [
            ("tauri.conf.json", include_str!("../tauri.conf.json")),
            (
                "tauri.updater.conf.json",
                include_str!("../tauri.updater.conf.json"),
            ),
        ] {
            assert!(!text.to_lowercase().contains(&skip), "{name}");
        }
        // The release found is downloaded and then installed by the plugin,
        // which verifies between the two; the bytes are never written out
        // and run by this side.
        let source = crate::source_scan::text(include_str!("updater.rs"));
        let rest = &source[source
            .find("pub async fn install_update(app: AppHandle")
            .expect("the install")..];
        let install = &rest[..rest.find("\n}\n").expect("the end of the command")];
        assert!(install.contains(".download("), "{install}");
        assert!(install.contains("update.install(installer)"), "{install}");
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
            not_here: None,
        };
        let json = serde_json::to_value(&found).unwrap();
        assert_eq!(json["current"], "2.9.0");
        assert_eq!(json["available"]["version"], "2.9.1");
        assert_eq!(json["available"]["notes"], "Fixes.");
        assert!(json["available"]["date"].is_null());
        let none = UpdateCheck {
            current: "2.9.0".into(),
            available: None,
            not_here: None,
        };
        assert!(serde_json::to_value(&none).unwrap()["available"].is_null());
        assert!(json["notHere"].is_null());
        let elsewhere = UpdateCheck {
            current: "2.9.0".into(),
            available: None,
            not_here: Some(NotHere {
                version: Some("2.9.1".into()),
                platform: "Windows".into(),
            }),
        };
        let json = serde_json::to_value(&elsewhere).unwrap();
        assert_eq!(json["notHere"]["version"], "2.9.1");
        assert_eq!(json["notHere"]["platform"], "Windows");
        assert!(json["available"].is_null());
    }

    /// A release newer than this copy that names no build for this
    /// platform is told apart from every failure of a check, and its
    /// version is kept to be said; one that is not newer keeps nothing.
    #[test]
    fn a_newer_release_without_this_platform_is_no_failed_check() {
        assert!(no_build_for_this_platform(&E::TargetNotFound(
            "windows-x86_64".into()
        )));
        assert!(no_build_for_this_platform(&E::TargetsNotFound(vec![
            "windows-x86_64-nsis".into(),
            "windows-x86_64".into()
        ])));
        for other in [
            E::ReleaseNotFound,
            E::Network("x".into()),
            E::SignatureUtf8("x".into()),
            E::AuthenticationFailed,
        ] {
            assert!(!no_build_for_this_platform(&other), "{other}");
        }
        let version = |v: &str| semver::Version::parse(v).unwrap();
        let newer = Newer::default();
        assert!(!is_newer(&version("2.35.0"), &version("2.35.0"), &newer));
        assert!(!is_newer(&version("2.35.0"), &version("2.34.2"), &newer));
        assert_eq!(*newer.lock().unwrap(), None);
        assert!(is_newer(&version("2.35.0"), &version("2.36.0"), &newer));
        assert_eq!(newer.lock().unwrap().as_deref(), Some("2.36.0"));
        // The check answers with it and does not end in an error.
        let source = include_str!("updater.rs");
        let rest = &source[source
            .find("pub async fn check_for_update(\n    app: AppHandle")
            .expect("the check")..];
        let check = &rest[..rest.find("\n}\n").expect("the end of the command")];
        assert!(
            check.contains("Err(e) if no_build_for_this_platform(&e) => {"),
            "{check}"
        );
        assert!(["Windows", "macOS", "Linux"].contains(&PLATFORM));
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
