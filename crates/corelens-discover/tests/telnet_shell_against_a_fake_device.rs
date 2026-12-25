//! The terminal panel's telnet session, against a server that behaves like
//! a switch: options first, a banner, Username and Password, a prompt.
//!
//! No real device was available to test against; the exchange is what a
//! Cisco does on telnet, with a request to be told the window size.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use corelens_discover::awake::KeepAwake;
use corelens_discover::ssh::{Credentials, Secret, SshError};
use corelens_discover::telnet::{ShellLogin, TelnetShell};

const IAC: u8 = 255;
const DO: u8 = 253;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;
const NOP: u8 = 241;
const OPT_ECHO: u8 = 1;
const OPT_SGA: u8 = 3;
const OPT_NAWS: u8 = 31;

const WAIT: Duration = Duration::from_secs(5);

fn login() -> Credentials {
    Credentials {
        username: "fake-user".into(),
        password: Secret::new("not-a-real-password".to_string()),
        enable_password: None,
    }
}

/// Reads until `want` has arrived, and returns everything read.
async fn until(socket: &mut TcpStream, seen: &mut Vec<u8>, want: &[u8]) {
    let mut buf = [0u8; 1024];
    while !seen.windows(want.len()).any(|w| w == want) {
        let n = tokio::time::timeout(WAIT, socket.read(&mut buf))
            .await
            .expect("the client went quiet")
            .unwrap();
        assert!(n > 0, "the client hung up waiting for {want:?}");
        seen.extend_from_slice(&buf[..n]);
    }
}

/// A switch. Every byte the client sends is handed to the test through
/// `heard`, and the test says what the switch says through `say`.
async fn fake_switch(
    ask_login: bool,
) -> (
    u16,
    mpsc::UnboundedReceiver<Vec<u8>>,
    mpsc::UnboundedSender<Vec<u8>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heard_tx, heard) = mpsc::unbounded_channel();
    let (say, mut said) = mpsc::unbounded_channel::<Vec<u8>>();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        socket
            .write_all(&[IAC, WILL, OPT_ECHO, IAC, WILL, OPT_SGA, IAC, DO, OPT_NAWS])
            .await
            .unwrap();
        socket
            .write_all(b"\r\nUnauthorised access prohibited.\r\nUsername: ")
            .await
            .unwrap();
        if ask_login {
            let mut seen = Vec::new();
            until(&mut socket, &mut seen, b"\r\n").await;
            heard_tx.send(std::mem::take(&mut seen)).unwrap();
            socket.write_all(b"\r\nPassword: ").await.unwrap();
            until(&mut socket, &mut seen, b"\r\n").await;
            heard_tx.send(std::mem::take(&mut seen)).unwrap();
            socket
                .write_all(b"\r\nWelcome to the lab.\r\nSW-TELNET#")
                .await
                .unwrap();
        }
        let mut buf = [0u8; 1024];
        loop {
            tokio::select! {
                n = socket.read(&mut buf) => match n {
                    Ok(0) | Err(_) => return,
                    Ok(n) => { let _ = heard_tx.send(buf[..n].to_vec()); }
                },
                line = said.recv() => match line {
                    Some(line) => socket.write_all(&line).await.unwrap(),
                    None => return,
                },
            }
        }
    });
    (port, heard, say)
}

/// What the switch heard until `want` was in it.
async fn heard_until(heard: &mut mpsc::UnboundedReceiver<Vec<u8>>, want: &[u8]) -> Vec<u8> {
    let mut all = Vec::new();
    while !all.windows(want.len()).any(|w| w == want) {
        let more = tokio::time::timeout(WAIT, heard.recv())
            .await
            .expect("the switch heard nothing more")
            .expect("the switch is gone");
        all.extend_from_slice(&more);
    }
    all
}

/// The two lines of the login, which the switch passes on first.
async fn past_login(heard: &mut mpsc::UnboundedReceiver<Vec<u8>>) {
    for _ in 0..2 {
        tokio::time::timeout(WAIT, heard.recv())
            .await
            .expect("the login was not heard")
            .unwrap();
    }
}

async fn open(port: u16, credentials: Option<&Credentials>) -> TelnetShell {
    let login = credentials.map_or(ShellLogin::Ask, ShellLogin::Saved);
    open_with(port, login).await
}

async fn open_with(port: u16, login: ShellLogin<'_>) -> TelnetShell {
    TelnetShell::open("127.0.0.1", port, login, WAIT, WAIT, 120, 30)
        .await
        .expect("the session should open")
}

/// A login typed in the form: a user name and a password, or a password
/// alone.
fn typed_login(username: &str) -> Credentials {
    Credentials {
        username: username.into(),
        password: Secret::new("typed-not-a-password".to_string()),
        enable_password: None,
    }
}

/// How many times `needle` is in `hay`.
fn times(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len()).filter(|w| *w == needle).count()
}

#[tokio::test]
async fn logs_in_with_the_saved_login_and_starts_at_the_prompt() {
    let (port, mut heard, _say) = fake_switch(true).await;
    let mut shell = open(port, Some(&login())).await;

    // The user name and the password went where each was asked for.
    let first = heard_until(&mut heard, b"\r\n").await;
    assert!(first.ends_with(b"fake-user\r\n"), "{first:?}");
    let second = heard_until(&mut heard, b"\r\n").await;
    assert_eq!(second, b"not-a-real-password\r\n");

    // What the device said after the password is on the screen first,
    // its prompt with it.
    let greeting = String::from_utf8(
        tokio::time::timeout(WAIT, shell.read())
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert!(greeting.contains("Welcome to the lab."), "{greeting:?}");
    assert!(greeting.ends_with("SW-TELNET#"), "{greeting:?}");
    shell.close().await;
}

#[tokio::test]
async fn tells_the_device_the_window_size_it_asked_for_and_each_change() {
    let (port, mut heard, _say) = fake_switch(true).await;
    let mut shell = open(port, Some(&login())).await;
    // Asked during the login: the answer and the size together.
    let opening = heard_until(&mut heard, &[IAC, SE]).await;
    let agreed = [
        IAC, WILL, OPT_NAWS, IAC, SB, OPT_NAWS, 0, 120, 0, 30, IAC, SE,
    ];
    assert!(
        opening.windows(agreed.len()).any(|w| w == agreed),
        "{opening:?}"
    );

    let _password = heard.recv().await;
    shell.resize(100, 40).await.unwrap();
    let resized = heard_until(&mut heard, &[IAC, SE]).await;
    assert_eq!(resized, vec![IAC, SB, OPT_NAWS, 0, 100, 0, 40, IAC, SE]);
    shell.close().await;
}

#[tokio::test]
async fn sends_what_is_typed_and_shows_what_comes_back() {
    let (port, mut heard, say) = fake_switch(true).await;
    let mut shell = open(port, Some(&login())).await;
    let _greeting = shell.read().await.unwrap();
    past_login(&mut heard).await;

    shell.send(b"show clock\r").await.unwrap();
    let line = heard_until(&mut heard, b"show clock\r\n").await;
    assert_eq!(line, b"show clock\r\n");

    // The device's answer, with an option request in the middle of it,
    // comes out as the text alone.
    say.send(
        [
            b"show clock\r\n*12:00:00".as_slice(),
            &[IAC, WILL, OPT_SGA],
            b" UTC\r\nSW-TELNET#",
        ]
        .concat(),
    )
    .unwrap();
    let mut screen = Vec::new();
    while !screen.ends_with(b"SW-TELNET#") {
        screen.extend(
            tokio::time::timeout(WAIT, shell.read())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    assert_eq!(screen, b"show clock\r\n*12:00:00 UTC\r\nSW-TELNET#");
    shell.close().await;
}

#[tokio::test]
async fn a_keepalive_types_nothing_into_a_line_being_written() {
    let (port, mut heard, _say) = fake_switch(true).await;
    let mut shell = open(port, Some(&login())).await;
    past_login(&mut heard).await;

    let mut awake = KeepAwake::new(true);
    awake.saw(b"SW-TELNET#show ver");
    let nudged = shell.stay_awake(&mut awake).await.unwrap();
    assert!(!nudged);
    let tick = heard_until(&mut heard, &[IAC, NOP]).await;
    assert_eq!(tick, vec![IAC, NOP]);
    shell.close().await;
}

#[tokio::test]
async fn without_a_saved_login_the_device_asks_on_the_screen() {
    let (port, mut heard, say) = fake_switch(false).await;
    let mut shell = open(port, None).await;

    let mut screen = Vec::new();
    while !screen.ends_with(b"Username: ") {
        screen.extend(
            tokio::time::timeout(WAIT, shell.read())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    assert!(String::from_utf8_lossy(&screen).contains("Unauthorised access prohibited."));

    // Nothing was typed for the person: only the answers to the options.
    let answers = heard_until(&mut heard, &[IAC, SE]).await;
    assert!(!answers.windows(4).any(|w| w == b"fake"));

    shell.send(b"someone\r").await.unwrap();
    let typed = heard_until(&mut heard, b"\r\n").await;
    assert!(typed.ends_with(b"someone\r\n"), "{typed:?}");
    say.send(b"\r\nPassword: ".to_vec()).unwrap();
    let mut screen = Vec::new();
    while !screen.ends_with(b"Password: ") {
        screen.extend(
            tokio::time::timeout(WAIT, shell.read())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    shell.close().await;
}

#[tokio::test]
async fn a_refused_login_is_said_as_that() {
    // Asks for the name, then the password, then again: refused.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        socket.write_all(b"Username: ").await.unwrap();
        let mut seen = Vec::new();
        until(&mut socket, &mut seen, b"\r\n").await;
        socket.write_all(b"\r\nPassword: ").await.unwrap();
        seen.clear();
        until(&mut socket, &mut seen, b"\r\n").await;
        socket
            .write_all(b"\r\n% Login invalid\r\n\r\nUsername: ")
            .await
            .unwrap();
        let _ = socket.read(&mut [0u8; 64]).await;
    });
    let refused = TelnetShell::open(
        "127.0.0.1",
        port,
        ShellLogin::Saved(&login()),
        WAIT,
        WAIT,
        80,
        24,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
}

/// A person's session waits for the device to ask, as it always did: a
/// device slow to draw its first question is typed nothing meanwhile, not
/// a line end it would take for an empty user name, and the saved login
/// goes to its questions when they come.
#[tokio::test]
async fn a_device_slow_to_ask_is_typed_nothing_until_it_asks() {
    let slow = corelens_discover::telnet::LOGIN_QUIET + Duration::from_secs(1);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heard_tx, mut heard) = mpsc::unbounded_channel::<Vec<u8>>();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        // Whatever arrives while the device says nothing.
        let mut early = Vec::new();
        let mut buf = [0u8; 256];
        let until_it_asks = tokio::time::Instant::now() + slow;
        while let Ok(Ok(n)) = tokio::time::timeout_at(until_it_asks, socket.read(&mut buf)).await {
            if n == 0 {
                return;
            }
            early.extend_from_slice(&buf[..n]);
        }
        heard_tx.send(early).unwrap();
        socket.write_all(b"\r\nUsername: ").await.unwrap();
        let mut seen = Vec::new();
        until(&mut socket, &mut seen, b"\r\n").await;
        heard_tx.send(std::mem::take(&mut seen)).unwrap();
        socket.write_all(b"\r\nPassword: ").await.unwrap();
        until(&mut socket, &mut seen, b"\r\n").await;
        heard_tx.send(std::mem::take(&mut seen)).unwrap();
        socket.write_all(b"\r\nSW-LATE#").await.unwrap();
        let _ = socket.read(&mut buf).await;
    });
    let shell = TelnetShell::open(
        "127.0.0.1",
        port,
        ShellLogin::Saved(&login()),
        WAIT,
        slow + Duration::from_secs(15),
        80,
        24,
    )
    .await
    .expect("the session opens once the device asks");
    let mut all = Vec::new();
    while let Ok(more) = heard.try_recv() {
        all.push(more);
    }
    assert_eq!(
        all,
        vec![
            Vec::new(),
            b"fake-user\r\n".to_vec(),
            b"not-a-real-password\r\n".to_vec()
        ],
        "nothing while the device was quiet, then each answer once"
    );
    shell.close().await;
}

/// A device with only a line password asks for a password and no user
/// name. The saved login's password is not the answer, and is not sent:
/// the question is on the screen for the person.
#[tokio::test]
async fn a_line_password_is_left_to_the_person_and_the_saved_one_is_not_sent() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heard_tx, mut heard) = mpsc::unbounded_channel::<Vec<u8>>();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        socket
            .write_all(b"\r\nUser Access Verification\r\n\r\nPassword: ")
            .await
            .unwrap();
        let mut buf = [0u8; 256];
        loop {
            match socket.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    let _ = heard_tx.send(buf[..n].to_vec());
                }
            }
        }
    });
    let mut shell = open(port, Some(&login())).await;
    let mut screen = Vec::new();
    while !screen.ends_with(b"Password: ") {
        screen.extend(
            tokio::time::timeout(WAIT, shell.read())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    shell.send(b"typed-by-hand\r").await.unwrap();
    let sent = heard_until(&mut heard, b"\r\n").await;
    assert!(
        !sent
            .windows(b"not-a-real-password".len())
            .any(|w| w == b"not-a-real-password"),
        "the saved password went out: {sent:?}"
    );
    assert!(sent.ends_with(b"typed-by-hand\r\n"), "{sent:?}");
    shell.close().await;
}

/// Enter and a pasted line feed can arrive in two pieces; the end of the
/// line goes once.
#[tokio::test]
async fn a_line_end_split_between_two_pieces_goes_once() {
    let (port, mut heard, _say) = fake_switch(true).await;
    let mut shell = open(port, Some(&login())).await;
    past_login(&mut heard).await;
    shell.send(b"a\r").await.unwrap();
    shell.send(b"\nb\r").await.unwrap();
    let sent = heard_until(&mut heard, b"b\r\n").await;
    assert_eq!(sent, b"a\r\nb\r\n");
    shell.close().await;
}

/// A device that asks what `asks` holds, one question after each line it
/// is sent, then says `last`. Every byte the client sends is handed on.
async fn asking_device(
    asks: &'static [&'static [u8]],
    last: &'static [u8],
) -> (u16, mpsc::UnboundedReceiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heard_tx, heard) = mpsc::unbounded_channel::<Vec<u8>>();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 256];
        for ask in asks {
            socket.write_all(ask).await.unwrap();
            let mut line = Vec::new();
            while !line.ends_with(b"\r\n") {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => {
                        line.extend_from_slice(&buf[..n]);
                        let _ = heard_tx.send(buf[..n].to_vec());
                    }
                }
            }
        }
        socket.write_all(last).await.unwrap();
        loop {
            match socket.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    let _ = heard_tx.send(buf[..n].to_vec());
                }
            }
        }
    });
    (port, heard)
}

/// Everything the device heard until the client hung up.
async fn heard_to_the_end(heard: &mut mpsc::UnboundedReceiver<Vec<u8>>) -> Vec<u8> {
    let mut all = Vec::new();
    while let Some(more) = tokio::time::timeout(WAIT, heard.recv())
        .await
        .expect("the client never hung up")
    {
        all.extend_from_slice(&more);
    }
    all
}

/// A user name and a password typed in the form answer the device's two
/// questions, as a saved login does, and the session starts at the prompt.
#[tokio::test]
async fn a_typed_login_answers_both_questions_and_starts_at_the_prompt() {
    let (port, mut heard, _say) = fake_switch(true).await;
    let mut shell = open_with(port, ShellLogin::Typed(&typed_login("typed-user"))).await;

    let first = heard_until(&mut heard, b"\r\n").await;
    assert!(first.ends_with(b"typed-user\r\n"), "{first:?}");
    let second = heard_until(&mut heard, b"\r\n").await;
    assert_eq!(second, b"typed-not-a-password\r\n");

    let greeting = String::from_utf8(
        tokio::time::timeout(WAIT, shell.read())
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert!(greeting.ends_with("SW-TELNET#"), "{greeting:?}");
    shell.close().await;
}

/// A password typed with no user name was typed for this device as its
/// line password: it answers a password asked for with no user name.
#[tokio::test]
async fn a_password_typed_alone_answers_a_line_password() {
    let (port, mut heard) = asking_device(
        &[b"\r\nUser Access Verification\r\n\r\nPassword: "],
        b"\r\nSW-LINE>",
    )
    .await;
    let mut shell = open_with(port, ShellLogin::Typed(&typed_login(""))).await;
    let sent = heard_until(&mut heard, b"\r\n").await;
    assert_eq!(sent, b"typed-not-a-password\r\n");
    let greeting = String::from_utf8(
        tokio::time::timeout(WAIT, shell.read())
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert!(greeting.ends_with("SW-LINE>"), "{greeting:?}");
    shell.close().await;
}

/// Asked for again, the line password was refused: that is said, and the
/// password is not given a second time.
#[tokio::test]
async fn a_refused_line_password_is_said_as_that_and_was_given_once() {
    let (port, mut heard) = asking_device(
        &[b"Password: ", b"\r\nPassword: "],
        b"\r\n% Bad passwords\r\n",
    )
    .await;
    let refused = TelnetShell::open(
        "127.0.0.1",
        port,
        ShellLogin::Typed(&typed_login("")),
        WAIT,
        WAIT,
        80,
        24,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    let all = heard_to_the_end(&mut heard).await;
    assert_eq!(times(&all, b"typed-not-a-password"), 1, "{all:?}");
    assert_eq!(times(&all, b"\r\n"), 1, "one line was sent: {all:?}");
}

/// With a user name typed, a password asked for with no user name is not
/// that account's: it is left to the person, as it is for a saved login,
/// and the typed password is not sent.
#[tokio::test]
async fn with_a_user_name_typed_a_line_password_is_left_to_the_person() {
    let (port, mut heard) = asking_device(
        &[b"\r\nUser Access Verification\r\n\r\nPassword: "],
        b"\r\nSW-LINE>",
    )
    .await;
    let mut shell = open_with(port, ShellLogin::Typed(&typed_login("typed-user"))).await;
    let mut screen = Vec::new();
    while !screen.ends_with(b"Password: ") {
        screen.extend(
            tokio::time::timeout(WAIT, shell.read())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    shell.send(b"answered-by-hand\r").await.unwrap();
    let sent = heard_until(&mut heard, b"\r\n").await;
    assert_eq!(sent, b"answered-by-hand\r\n");
    shell.close().await;
}

/// A device that asks for a user name where only a password was typed is
/// not sent an empty line, which would be a failed login, nor the
/// password: its question is on the screen.
#[tokio::test]
async fn a_password_typed_alone_is_not_given_to_a_user_name_question() {
    let (port, mut heard, _say) = fake_switch(false).await;
    let mut shell = open_with(port, ShellLogin::Typed(&typed_login(""))).await;
    let mut screen = Vec::new();
    while !screen.ends_with(b"Username: ") {
        screen.extend(
            tokio::time::timeout(WAIT, shell.read())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    shell.send(b"someone\r").await.unwrap();
    let all = heard_until(&mut heard, b"\r\n").await;
    assert!(all.ends_with(b"someone\r\n"), "{all:?}");
    assert_eq!(times(&all, b"\r\n"), 1, "a line went before it: {all:?}");
    assert_eq!(times(&all, b"typed-not-a-password"), 0, "{all:?}");
    shell.close().await;
}

/// A typed login the device refuses is said as refused, and its password
/// went out once.
#[tokio::test]
async fn a_refused_typed_login_is_said_as_that() {
    let (port, mut heard) = asking_device(
        &[b"Username: ", b"\r\nPassword: "],
        b"\r\n% Login invalid\r\n\r\nUsername: ",
    )
    .await;
    let refused = TelnetShell::open(
        "127.0.0.1",
        port,
        ShellLogin::Typed(&typed_login("typed-user")),
        WAIT,
        WAIT,
        80,
        24,
    )
    .await;
    assert!(
        matches!(refused, Err(SshError::AuthFailed { .. })),
        "{:?}",
        refused.err()
    );
    let all = heard_to_the_end(&mut heard).await;
    assert_eq!(times(&all, b"typed-not-a-password"), 1, "{all:?}");
    assert_eq!(times(&all, b"typed-user"), 1, "{all:?}");
}
