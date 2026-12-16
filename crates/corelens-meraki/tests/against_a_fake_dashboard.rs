//! Drives the real client against a fake Dashboard.
//!
//! There is no Meraki key on the machine this was written on, so the client
//! has never had an answer from `api.meraki.com`. What *can* be proved without
//! one is everything that goes wrong between a request and an answer: paging,
//! the rate limit, a 429 with `Retry-After`, a refused key, an error message
//! that says what the Dashboard said — and that every request is a GET.
//!
//! The server is real and speaks HTTP over a socket, for the same reason the
//! SSH tests stand up a real server: the parts most likely to be wrong are the
//! ones a stubbed client cannot reach.

use std::sync::{Arc, Mutex};

use corelens_meraki::{Client, Error};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// What the fake Dashboard was asked, in order.
type Asked = Arc<Mutex<Vec<String>>>;

/// Stands up a server and returns the base URL to point a client at, shaped
/// like the real one — `…/api/v1` — so the paths a test sees are the paths
/// Meraki sees.
///
/// `answers` is built from that base, because a `Link: rel=next` has to point
/// back at this server.
async fn dashboard(answers: impl FnOnce(&str) -> Vec<String>) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let base = format!("http://127.0.0.1:{port}/api/v1");
    let answers = answers(&base);
    let asked: Asked = Arc::default();
    let seen = Arc::clone(&asked);

    tokio::spawn(async move {
        let mut answers = answers.into_iter();
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = vec![0u8; 4096];
            let read = socket.read(&mut buf).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..read]).to_string();
            let first = request.lines().next().unwrap_or("").to_string();
            let keyed = request.lines().any(|l| {
                l.to_ascii_lowercase()
                    .starts_with("authorization: bearer ")
            });
            seen.lock().expect("asked").push(if keyed {
                format!("{first} +key")
            } else {
                first
            });
            let body = answers.next().unwrap_or_else(|| {
                "HTTP/1.1 500 Server Error\r\nContent-Length: 0\r\n\r\n".to_string()
            });
            let _ = socket.write_all(body.as_bytes()).await;
            let _ = socket.flush().await;
            // The client sends `Connection: close` and reads to the end, so
            // the answer ends when the socket does.
            drop(socket);
        }
    });

    (base, asked)
}

fn ok(json: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{json}",
        json.len()
    )
}

fn page(json: &str, next: Option<&str>) -> String {
    let link = next
        .map(|u| format!("Link: <{u}>; rel=next\r\n"))
        .unwrap_or_default();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{link}Content-Length: {}\r\n\r\n{json}",
        json.len()
    )
}

#[tokio::test]
async fn the_customer_list_comes_back() {
    let (base, asked) = dashboard(|_| {
        vec![ok(
            r#"[{"id":"111","name":"Contoso Ltd"},{"id":"222","name":"Northwind"}]"#,
        )]
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");

    let orgs = client.organizations().await.expect("organisations");
    assert_eq!(orgs.len(), 2);
    assert_eq!(orgs[0].name, "Contoso Ltd");

    // Read-only, and the one thing a test can actually check about that: the
    // request that went out was a GET.
    let line = asked.lock().expect("asked")[0].clone();
    assert!(line.starts_with("GET /api/v1/organizations "), "{line}");
}

#[tokio::test]
async fn a_long_list_is_followed_page_by_page() {
    let (base, asked) = dashboard(|base| {
        let next = format!("{base}/organizations/111/networks?startingAfter=N_1");
        vec![
            page(
                r#"[{"id":"N_1","name":"HQ","productTypes":["appliance","switch"]}]"#,
                Some(&next),
            ),
            page(r#"[{"id":"N_2","name":"Branch"}]"#, None),
        ]
    })
    .await;

    let client = Client::for_testing(&base, "a-key").expect("client");
    let networks = client.networks("111").await.expect("networks");
    assert_eq!(networks.len(), 2, "both pages: {networks:?}");
    assert_eq!(networks[1].name, "Branch");

    let lines = asked.lock().expect("asked").clone();
    assert_eq!(lines.len(), 2, "one request per page: {lines:?}");
    assert!(
        lines[1].contains("startingAfter=N_1"),
        "the next link was followed: {lines:?}"
    );
}

#[tokio::test]
async fn a_rate_limit_is_waited_out_rather_than_failed() {
    let (base, asked) = dashboard(|_| {
        vec![
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n"
                .to_string(),
            ok(r#"[{"id":"111","name":"Contoso Ltd"}]"#),
        ]
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");

    let orgs = client.organizations().await.expect("the second attempt");
    assert_eq!(orgs.len(), 1);
    assert_eq!(asked.lock().expect("asked").len(), 2, "it asked again");
}

#[tokio::test]
async fn a_refused_key_says_so_in_words_a_person_can_act_on() {
    let (base, _) =
        dashboard(|_| vec!["HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_string()])
            .await;
    let client = Client::for_testing(&base, "wrong").expect("client");
    match client.organizations().await {
        Err(Error::Unauthorised) => {}
        other => panic!("expected an unauthorised error, got {other:?}"),
    }
}

#[tokio::test]
async fn an_error_repeats_what_the_dashboard_actually_said() {
    let body = r#"{"errors":["Organization not found"]}"#;
    let (base, _) = dashboard(|_| {
        vec![format!(
            "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )]
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");
    match client.organizations().await {
        Err(Error::Api { status, message }) => {
            assert_eq!(status, 404);
            assert_eq!(message, "Organization not found", "not just \"HTTP 404\"");
        }
        other => panic!("expected the API's own message, got {other:?}"),
    }
}

/// One organisation's refusal is that organisation's, with its own status
/// and words: a key every other organisation accepts was said to be refused,
/// and an organisation whose API access is off was said to have no networks.
#[tokio::test]
async fn an_organisation_that_refuses_its_networks_says_why_in_its_own_words() {
    let answer = |status: &str, body: &str| {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let (base, _) = dashboard(|_| {
        vec![
            answer(
                "404 Not Found",
                r#"{"errors":["API access is disabled for this organization"]}"#,
            ),
            answer("403 Forbidden", ""),
        ]
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");
    match client.networks("111").await {
        Err(e @ Error::Api { status: 404, .. }) => assert_eq!(
            e.to_string(),
            "API access is disabled for this organization (404)"
        ),
        other => panic!("expected the organisation's own refusal, got {other:?}"),
    }
    match client.networks("222").await {
        Err(e @ Error::Api { status: 403, .. }) => {
            assert_eq!(e.to_string(), "access denied (403)")
        }
        other => panic!("a 403 is not a refused key, got {other:?}"),
    }
}

fn redirect(to: &str) -> String {
    format!("HTTP/1.1 308 Permanent Redirect\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n")
}

/// The Dashboard sends an organisation to its regional shard
/// with a 308, and the official clients follow it with the key. Before this
/// the redirect was taken as an answer, and an empty body was handed to the
/// JSON decoder.
#[tokio::test]
async fn a_regional_redirect_is_followed_and_the_key_goes_with_it() {
    let (base, asked) = dashboard(|base| {
        vec![
            redirect(&format!("{base}/organizations?shard=n1")),
            ok(r#"[{"id":"111","name":"Contoso Ltd"}]"#),
        ]
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");

    let orgs = client.organizations().await.expect("followed to the shard");
    assert_eq!(orgs.len(), 1);
    let lines = asked.lock().expect("asked").clone();
    assert_eq!(lines.len(), 2, "one request, then the redirect: {lines:?}");
    assert!(
        lines[1].starts_with("GET /api/v1/organizations?shard=n1 "),
        "{lines:?}"
    );
    assert!(
        lines[1].ends_with("+key"),
        "the key was re-sent to the shard: {lines:?}"
    );
}

/// The other half: a redirect is followed only to Meraki. For a test
/// client that means loopback; anything else is refused with the host named,
/// and the key is never sent there.
#[tokio::test]
async fn a_redirect_off_meraki_is_refused_and_nothing_is_sent_there() {
    let (base, asked) = dashboard(|_| {
        vec![
            redirect("http://198.51.100.9/api/v1/organizations"),
            ok("[]"),
        ]
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");
    match client.organizations().await {
        Err(Error::Refused(why)) => assert!(why.contains("198.51.100.9"), "{why}"),
        other => panic!("expected a refusal naming the host, got {other:?}"),
    }
    assert_eq!(
        asked.lock().expect("asked").len(),
        1,
        "nothing was asked again"
    );
}

/// A `Link: rel=next` is a URL the Dashboard chose, and it is checked the
/// same way a redirect is.
#[tokio::test]
async fn a_next_page_off_meraki_is_refused() {
    let (base, _) = dashboard(|_| {
        vec![page(
            r#"[{"id":"N_1","name":"HQ"}]"#,
            Some("http://198.51.100.9/api/v1/x"),
        )]
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");
    match client.networks("111").await {
        Err(Error::Refused(why)) => assert!(why.contains("198.51.100.9"), "{why}"),
        other => panic!("expected a refusal naming the host, got {other:?}"),
    }
}

#[tokio::test]
async fn a_key_never_travels_in_the_url() {
    // A key in a query string ends up in every log that records a URL. It goes
    // in a header, and this is the check that keeps it there.
    let (base, asked) = dashboard(|_| vec![ok("[]")]).await;
    let client = Client::for_testing(&base, "s3cret-key-value").expect("client");
    let _ = client.organizations().await.expect("organisations");
    let line = asked.lock().expect("asked")[0].clone();
    assert!(
        !line.contains("s3cret-key-value"),
        "the key reached the request line: {line}"
    );
}

/// A backup holds every switch. It read the first thirty of a network and
/// said nothing of the rest, and the count on screen was of the thirty.
#[tokio::test]
async fn a_backup_reads_every_switch_of_a_network() {
    let devices: Vec<String> = (1..=31)
        .map(|n| format!(r#"{{"serial":"Q-{n:04}","model":"MS120-8","networkId":"N_1"}}"#))
        .collect();
    let list = format!("[{}]", devices.join(","));
    let (base, asked) = dashboard(move |_| {
        let mut answers = vec![ok(&list)];
        answers.extend((0..80).map(|_| ok("[]")));
        answers
    })
    .await;
    let client = Client::for_testing(&base, "a-key").expect("client");
    let network: corelens_meraki::Network =
        serde_json::from_str(r#"{"id":"N_1","name":"Site","productTypes":["switch"]}"#)
            .expect("a network");

    let backup = client.backup_network(&network).await;
    assert_eq!(backup.switches.len(), 31);
    assert_eq!(backup.switches[30].serial, "Q-0031");
    let asked = asked.lock().expect("asked");
    assert!(
        asked
            .iter()
            .any(|l| l.starts_with("GET /api/v1/devices/Q-0031/switch/ports ")),
        "{asked:?}"
    );
    assert!(asked.iter().all(|l| l.starts_with("GET ")), "{asked:?}");
}

/// What goes into the request line is one line. An identifier with a line
/// ending in it would begin a second request on the same connection, of any
/// method, with the key after it.
#[tokio::test]
async fn an_identifier_that_is_not_one_line_is_refused_and_nothing_is_sent() {
    let (base, asked) = dashboard(|_| vec![ok("[]"), ok("[]")]).await;
    let client = Client::for_testing(&base, "a-key").expect("client");

    let two = "1 HTTP/1.1\r\nHost: x\r\n\r\nDELETE /api/v1/networks/L_1?x=";
    match client.networks(two).await {
        Err(Error::Refused(_)) => {}
        other => panic!("not refused: {other:?}"),
    }
    assert!(matches!(
        client.networks("1 2").await,
        Err(Error::Refused(_))
    ));
    assert!(
        asked.lock().expect("asked").is_empty(),
        "{:?}",
        asked.lock().expect("asked")
    );
}
