//! The bridge between `corelens-desktop-ai --mcp` and the running app.
//!
//! A named pipe on Windows, a Unix socket elsewhere, one connection per
//! tool call, newline-delimited JSON on it (the stdio framing, as the MCP
//! specification recommends for a custom byte-stream transport).
//!
//! **Both ends prove who they are before anything else is said.** The app
//! writes a fresh random key to a file only this user can read each time
//! it starts listening, and deletes it when it stops. Each side then shows
//! an HMAC over the other's nonce: the proxy checks the app's proof before
//! it sends a request, so a process that took the pipe's name first learns
//! nothing; the app checks the proxy's before it runs a tool, so a process
//! that cannot read the key can do nothing. The key never crosses the pipe.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

use crate::server::{Backend, BoxFuture, Outcome};

const HELLO: &str = "corelens-mcp-bridge/1";
/// A line longer than this ends the connection: nothing legitimate is.
const MAX_LINE: u64 = 4 << 20;
const HANDSHAKE: Duration = Duration::from_secs(5);
/// Longer than any tool's own limit, so a slow device reports its own
/// timeout rather than this one.
pub const CALL_LIMIT: Duration = Duration::from_secs(120);
/// For a tool that waits on a person (an approval): longer than the
/// longest wait Settings allows, plus the change itself.
pub const LONG_CALL_LIMIT: Duration = Duration::from_secs(75 * 60);

pub const NOT_LISTENING: &str = "Corelens Desktop AI is not running, or \"Let AI assistants use Corelens\" is off in its Settings → AI (on the start screen). \
Start the app, open the customer's project, switch it on, and try again.";
pub const LOCAL_ONLY: &str = "Local-only mode is on in Corelens Desktop AI, for every workspace or for the workspace of the project open in it, \
so its AI bridge is off and refuses every tool call: nothing Corelens holds reaches an outside assistant while it is. To use the bridge, \
turn Local only off in Corelens → Settings → AI (this computer's switch, on the start screen) or, inside a project, under This workspace (that workspace's switch), or open a project of a workspace that is not local only.";
/// A call refused because the project open in the window is in a
/// workspace that does not let assistants use Corelens.
pub const NOT_ALLOWED: &str = "The project open in Corelens Desktop AI is in a workspace that does not let assistants use Corelens, \
so this call was refused and nothing of the project was read. The engineer can allow it for that workspace in Corelens: open one of its projects, then Settings → AI → This workspace → Let assistants use Corelens, \
or open a project of a workspace that allows it. corelens_status says what is open.";
/// A call refused because no project is open: there is no workspace that
/// could let an assistant in.
pub const NOTHING_OPEN: &str = "No project is open in Corelens Desktop AI, so this call was refused: an assistant may use only the project open \
in its window, and only where that project's workspace lets assistants use Corelens. The engineer opens one; then ask again. \
corelens_status says what is open.";
/// What `corelens_status` answers while every other tool is refused
/// because the open project's workspace does not allow assistants. It
/// names nothing of the project.
pub const STATUS_NOT_ALLOWED: &str = "Corelens Desktop AI is running and a project is open in it, but that project's workspace does not let \
assistants use Corelens, so every tool but corelens_status is refused and nothing of the project is shown. Tell the engineer: to allow it, \
turn on Let assistants use Corelens for that workspace in Corelens, in the project's Settings → AI → This workspace, or open a project of a workspace that allows it.";
/// What `corelens_status` answers with no project open.
pub const STATUS_NOTHING_OPEN: &str = "Corelens Desktop AI is running, but no project is open in it, so every tool but corelens_status is refused. \
Tell the engineer: open the customer's project in Corelens, in a workspace that lets assistants use Corelens, and ask again.";
/// A call whose answer was not sent because what is open changed while it
/// ran: another project, the project moved to another workspace, or its
/// workspace stopped allowing assistants.
pub const OPEN_CHANGED: &str = "What is open in Corelens Desktop AI changed while this call ran - another project, the project moved to another \
workspace, or its workspace no longer letting assistants use Corelens - so its answer was not sent. corelens_status says what is open now.";
pub const BUSY: &str =
    "Corelens Desktop AI is running, but every connection to it stayed busy for 10 seconds. \
Try again; if it keeps happening, ask for fewer things at once.";
pub const NOT_PROVEN: &str = "Whatever answered on the Corelens bridge could not prove it is this computer's Corelens Desktop AI, \
so nothing was sent to it. Close Corelens Desktop AI, start it again, and retry.";

/// Where the bridge is, and the file holding its key.
#[derive(Debug, Clone)]
pub struct Endpoint {
    /// The socket path (Unix) or the pipe name (Windows).
    pub address: String,
    pub key_file: PathBuf,
    /// Present while the app's local-only mode is on, for every workspace
    /// or for the open project's: the proxy then refuses every call without
    /// connecting, and says why. Looked for at each call, so the app
    /// turning it on or off, or opening another project, holds from the
    /// next call of a proxy already running.
    pub local_only_file: PathBuf,
    /// Where the proxy writes the calls it refuses on its own, for the app
    /// to record ([`crate::refusals`]).
    pub refusals_dir: PathBuf,
}

/// The endpoint for the app whose data folder is `data_dir`.
pub fn endpoint(data_dir: &Path) -> Endpoint {
    let key_file = data_dir.join("mcp.key");
    let local_only_file = data_dir.join("mcp.local-only");
    let refusals_dir = data_dir.join(crate::refusals::DIR);
    #[cfg(windows)]
    {
        let user: String = std::env::var("USERNAME")
            .unwrap_or_default()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Endpoint {
            address: format!(r"\\.\pipe\corelens-desktop-ai-mcp-{user}"),
            key_file,
            local_only_file,
            refusals_dir,
        }
    }
    #[cfg(not(windows))]
    {
        Endpoint {
            address: socket_for(data_dir, &short_folders())
                .to_string_lossy()
                .into_owned(),
            key_file,
            local_only_file,
            refusals_dir,
        }
    }
}

/// The longest a Unix socket's path may be, in bytes: 103 and a terminator
/// on a Mac and the BSDs, 107 on Linux. The shorter is kept everywhere.
#[cfg(not(windows))]
const SOCKET_PATH_MAX: usize = 103;

/// The socket's path: in the data folder where that fits in a socket's
/// name, as it always was, so an app and an `--mcp` of different versions
/// find each other. Where it does not fit (the Mac App Store's sandbox
/// keeps an app's data under `~/Library/Containers/<identifier>/Data/…`,
/// which is too long by itself), in the first of `short` where it does,
/// under a name made from the data folder's path: both ends work it out
/// from the same folder, and two data folders never share a socket.
#[cfg(not(windows))]
fn socket_for(data_dir: &Path, short: &[PathBuf]) -> PathBuf {
    use sha2::Digest as _;
    use std::os::unix::ffi::OsStrExt as _;
    let own = data_dir.join("mcp.sock");
    if own.as_os_str().len() <= SOCKET_PATH_MAX {
        return own;
    }
    // A short name: a sandboxed Mac app's temporary folder is
    // `~/Library/Containers/<identifier>/Data/tmp/`, which with the
    // account's name and the identifier leaves this little.
    let digest = Sha256::digest(data_dir.as_os_str().as_bytes());
    let name = format!("mcp-{}.sock", hex::encode(&digest[..4]));
    short
        .iter()
        .map(|folder| folder.join(&name))
        .find(|path| path.as_os_str().len() <= SOCKET_PATH_MAX)
        // Nowhere short enough: the bind says so, as it did.
        .unwrap_or(own)
}

/// Folders of this account's own with a short path, best first.
#[cfg(not(windows))]
fn short_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    #[cfg(target_os = "macos")]
    folders.extend(macos_temp_folder());
    #[cfg(not(target_os = "macos"))]
    folders.extend(
        std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
    );
    folders.push(std::env::temp_dir());
    folders
}

/// This account's temporary folder as the system gives it, which inside a
/// sandbox is the app's own, `Data/tmp` in its container. Asked of the
/// system and not read from `TMPDIR`, which the program that starts
/// `--mcp` may have set to something else than the app's.
#[cfg(target_os = "macos")]
fn macos_temp_folder() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    // <unistd.h>: _CS_DARWIN_USER_TEMP_DIR.
    const CS_DARWIN_USER_TEMP_DIR: std::ffi::c_int = 65537;
    extern "C" {
        fn confstr(name: std::ffi::c_int, buf: *mut std::ffi::c_char, len: usize) -> usize;
    }
    let mut buf = vec![0u8; 1024];
    // SAFETY: `buf` is writable for `buf.len()` bytes, which is the length
    // passed; confstr writes at most that many, terminator included.
    let needed = unsafe { confstr(CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr().cast(), buf.len()) };
    if needed == 0 || needed > buf.len() {
        return None;
    }
    buf.truncate(needed - 1);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

type HmacSha256 = Hmac<Sha256>;

fn proof(key: &[u8], role: &str, first: &[u8], second: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(role.as_bytes());
    mac.update(first);
    mac.update(second);
    mac.finalize().into_bytes().to_vec()
}

fn verify(key: &[u8], role: &str, first: &[u8], second: &[u8], shown: &str) -> bool {
    let Ok(shown) = hex::decode(shown) else {
        return false;
    };
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(role.as_bytes());
    mac.update(first);
    mac.update(second);
    mac.verify_slice(&shown).is_ok()
}

fn nonce() -> [u8; 32] {
    let mut n = [0u8; 32];
    getrandom::getrandom(&mut n).expect("the operating system's random source");
    n
}

/// A new key, written where only this user can read it.
pub fn write_key(path: &Path) -> std::io::Result<Vec<u8>> {
    let key = nonce().to_vec();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    // On Windows the data folder is under the user's own profile, whose
    // permissions the file inherits.
    use std::io::Write;
    opts.open(path)?.write_all(hex::encode(&key).as_bytes())?;
    Ok(key)
}

pub fn read_key(path: &Path) -> Option<Vec<u8>> {
    let text = std::fs::read_to_string(path).ok()?;
    hex::decode(text.trim()).ok().filter(|k| k.len() == 32)
}

async fn read_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Option<Value> {
    let mut buf = Vec::new();
    let mut limited = (&mut *reader).take(MAX_LINE);
    let n = limited.read_until(b'\n', &mut buf).await.ok()?;
    if n == 0 || !buf.ends_with(b"\n") {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

async fn write_line<W: AsyncWrite + Unpin>(writer: &mut W, value: &Value) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    writer.write_all(&line).await?;
    writer.flush().await
}

/// What `corelens_status` adds when the proxy that asked is not of this
/// build: its tool list is not the window's.
pub const STALE_PROXY: &str = "Warning: the Corelens MCP server this client started (corelens-desktop-ai --mcp) is not from the same build as the Corelens window, \
so the tools this client was given are not the window's - it may have no propose_config_change, propose_save_config or get_change_status. \
Tell the engineer: in Corelens, Settings → AI → Let AI assistants use Corelens, copy the setup command again and run it (it names this installation's \
executable), then restart the client or reconnect its MCP servers.";

/// The proxy's half of one call on an open stream.
pub async fn call_over<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    key: &[u8],
    tool: &str,
    arguments: Value,
    client: Option<&str>,
) -> Outcome {
    call_with(
        stream,
        key,
        tool,
        arguments,
        client,
        Some(crate::tools::fingerprint()),
    )
    .await
}

/// One call, sending `tools` as the proxy's tool-list fingerprint (none,
/// as a proxy from before it was sent).
async fn call_with<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    key: &[u8],
    tool: &str,
    arguments: Value,
    client: Option<&str>,
    tools: Option<&str>,
) -> Outcome {
    let (read, mut write) = tokio::io::split(stream);
    let mut read = BufReader::new(read);
    let mine = nonce();
    let handshake = async {
        write_line(
            &mut write,
            &json!({ "hello": HELLO, "nonce": hex::encode(mine) }),
        )
        .await
        .ok()?;
        let reply = read_line(&mut read).await?;
        let theirs = hex::decode(reply.get("nonce")?.as_str()?).ok()?;
        if !verify(key, "server", &mine, &theirs, reply.get("proof")?.as_str()?) {
            return Some(false);
        }
        write_line(
            &mut write,
            &json!({ "proof": hex::encode(proof(key, "client", &theirs, &mine)) }),
        )
        .await
        .ok()?;
        let ok = read_line(&mut read).await?;
        Some(ok.get("ok") == Some(&json!(true)))
    };
    match tokio::time::timeout(HANDSHAKE, handshake).await {
        Ok(Some(true)) => {}
        Ok(Some(false)) | Ok(None) | Err(_) => return Outcome::error(NOT_PROVEN),
    }
    if write_line(
        &mut write,
        &json!({ "tool": tool, "arguments": arguments, "client": client, "tools": tools }),
    )
    .await
    .is_err()
    {
        return Outcome::error(
            "The connection to Corelens Desktop AI closed before the request was sent. Try again.",
        );
    }
    let limit = if crate::tools::find(tool).is_some_and(|t| t.long_running) {
        LONG_CALL_LIMIT
    } else {
        CALL_LIMIT
    };
    match tokio::time::timeout(limit, read_line(&mut read)).await {
        Ok(Some(v)) => serde_json::from_value(v).unwrap_or_else(|_| Outcome::error("Corelens Desktop AI sent an answer this version does not read.")),
        Ok(None) => Outcome::error("Corelens Desktop AI closed the connection without answering (it may have been closed). Try again."),
        Err(_) => Outcome::error(format!("Corelens Desktop AI did not answer within {} seconds.", limit.as_secs())),
    }
}

/// The app's half of one connection: prove, check, run one tool, answer.
pub async fn serve_over<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    key: &[u8],
    backend: &dyn Backend,
) {
    let (read, mut write) = tokio::io::split(stream);
    let mut read = BufReader::new(read);
    let handshake = async {
        let hello = read_line(&mut read).await?;
        if hello.get("hello")?.as_str()? != HELLO {
            return None;
        }
        let theirs = hex::decode(hello.get("nonce")?.as_str()?)
            .ok()
            .filter(|n| n.len() == 32)?;
        let mine = nonce();
        write_line(&mut write, &json!({ "nonce": hex::encode(mine), "proof": hex::encode(proof(key, "server", &theirs, &mine)) })).await.ok()?;
        let answer = read_line(&mut read).await?;
        Some(verify(
            key,
            "client",
            &mine,
            &theirs,
            answer.get("proof")?.as_str()?,
        ))
    };
    match tokio::time::timeout(HANDSHAKE, handshake).await {
        Ok(Some(true)) => {}
        _ => return,
    }
    if write_line(&mut write, &json!({ "ok": true }))
        .await
        .is_err()
    {
        return;
    }
    let Some(request) = read_line(&mut read).await else {
        return;
    };
    let tool = request
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let arguments = request
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let client = request
        .get("client")
        .and_then(Value::as_str)
        .map(|c| c.chars().take(100).collect::<String>());
    let mut outcome = backend.call(&tool, arguments, client.as_deref()).await;
    if tool == "corelens_status"
        && request.get("tools").and_then(Value::as_str) != Some(crate::tools::fingerprint())
    {
        outcome.text = format!("{}\n\n{STALE_PROXY}", outcome.text);
    }
    let _ = write_line(
        &mut write,
        &serde_json::to_value(&outcome).unwrap_or(Value::Null),
    )
    .await;
}

/// The bridge as the proxy sees it: every tool call goes to the app.
pub struct Client {
    pub endpoint: Endpoint,
}

impl Backend for Client {
    fn call<'a>(
        &'a self,
        tool: &'a str,
        arguments: Value,
        client: Option<&'a str>,
    ) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            if self.endpoint.local_only_file.exists() {
                // The app never hears of this call, so it is written down
                // for the app to record; a refusal that cannot be is still
                // a refusal.
                if let Err(e) = crate::refusals::append(
                    &self.endpoint.refusals_dir,
                    tool,
                    client,
                    crate::refusals::LOCAL_ONLY,
                ) {
                    if crate::server::debug() {
                        eprintln!("corelens-mcp: tools/call {tool}: the refusal could not be written down: {e}");
                    }
                }
                return Outcome::error(LOCAL_ONLY);
            }
            // Read per call: the app writes a new key each time it starts.
            let Some(key) = read_key(&self.endpoint.key_file) else {
                return Outcome::error(NOT_LISTENING);
            };
            match connect(&self.endpoint.address).await {
                Ok(stream) => call_over(stream, &key, tool, arguments, client).await,
                Err(e) => {
                    if crate::server::debug() {
                        eprintln!(
                            "corelens-mcp: tools/call {tool}: the bridge did not connect: {e}"
                        );
                    }
                    Outcome::error(if is_busy(&e) { BUSY } else { NOT_LISTENING })
                }
            }
        })
    }
}

/// Every instance of the pipe taken: the app is there, only busy.
#[cfg(windows)]
const ERROR_PIPE_BUSY: i32 = 231;

fn is_busy(e: &std::io::Error) -> bool {
    #[cfg(windows)]
    {
        e.raw_os_error() == Some(ERROR_PIPE_BUSY)
    }
    #[cfg(not(windows))]
    {
        let _ = e;
        false
    }
}

#[cfg(unix)]
async fn connect(address: &str) -> std::io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(address).await
}

#[cfg(windows)]
async fn connect(
    address: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    // Every instance busy: the app is there and opens the next one as soon
    // as its accept loop runs, so wait for it. A Unix socket queues the
    // client instead; a pipe turns it away. No pipe at all is answered at
    // once.
    let start = std::time::Instant::now();
    loop {
        match ClientOptions::new().open(address) {
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    && start.elapsed() < Duration::from_secs(10) =>
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            other => return other,
        }
    }
}

/// A listening bridge; stopping it removes the endpoint and the key.
pub struct Listening {
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    endpoint: Endpoint,
}

impl Listening {
    pub async fn stop(mut self) {
        self.shut();
        if let Some(t) = self.task.take() {
            let _ = t.await;
        }
    }

    fn shut(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        let _ = std::fs::remove_file(&self.endpoint.key_file);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.endpoint.address);
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.shut();
    }
}

/// Starts listening, with a fresh key. Each connection is served on its
/// own task, so a slow device does not hold up another call.
pub async fn listen(endpoint: Endpoint, backend: Arc<dyn Backend>) -> std::io::Result<Listening> {
    let key = Arc::new(write_key(&endpoint.key_file)?);
    let (stop, mut stopped) = oneshot::channel::<()>();
    let task = spawn_accept(&endpoint.address, key, backend, async move {
        let _ = (&mut stopped).await;
    })?;
    Ok(Listening {
        stop: Some(stop),
        task: Some(task),
        endpoint,
    })
}

#[cfg(unix)]
fn spawn_accept(
    address: &str,
    key: Arc<Vec<u8>>,
    backend: Arc<dyn Backend>,
    stopped: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<tokio::task::JoinHandle<()>> {
    use std::os::unix::fs::PermissionsExt;
    // A socket left by an app that did not close cleanly.
    let _ = std::fs::remove_file(address);
    let listener = tokio::net::UnixListener::bind(address)?;
    std::fs::set_permissions(address, std::fs::Permissions::from_mode(0o600))?;
    Ok(tokio::spawn(async move {
        tokio::pin!(stopped);
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { continue };
                    let (key, backend) = (Arc::clone(&key), Arc::clone(&backend));
                    tokio::spawn(async move { serve_over(stream, &key, backend.as_ref()).await });
                }
            }
        }
    }))
}

#[cfg(windows)]
fn spawn_accept(
    address: &str,
    key: Arc<Vec<u8>>,
    backend: Arc<dyn Backend>,
    stopped: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<tokio::task::JoinHandle<()>> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let address = address.to_string();
    // The first instance claims the name: if another process holds it,
    // listening fails here rather than sharing the name with it.
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(&address)?;
    Ok(tokio::spawn(async move {
        tokio::pin!(stopped);
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                connected = server.connect() => {
                    if connected.is_err() {
                        continue;
                    }
                    let next = match ServerOptions::new().reject_remote_clients(true).create(&address) {
                        Ok(n) => n,
                        Err(_) => break,
                    };
                    let client = std::mem::replace(&mut server, next);
                    let (key, backend) = (Arc::clone(&key), Arc::clone(&backend));
                    tokio::spawn(async move { serve_over(client, &key, backend.as_ref()).await });
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Named;
    impl Backend for Named {
        fn call<'a>(
            &'a self,
            tool: &'a str,
            arguments: Value,
            _client: Option<&'a str>,
        ) -> BoxFuture<'a, Outcome> {
            Box::pin(async move { Outcome::ok(format!("ran {tool} with {arguments}")) })
        }
    }

    fn key(b: u8) -> Vec<u8> {
        vec![b; 32]
    }

    /// The endpoint for a test's own data folder. On Windows the pipe is
    /// named after the user, the same for every folder; a test's is named
    /// after its folder instead, so tests running at once, or an app on
    /// the same machine, never answer each other's calls.
    #[cfg(windows)]
    fn own(dir: &Path) -> Endpoint {
        let folder: String = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        Endpoint {
            address: format!(
                r"\\.\pipe\corelens-desktop-ai-mcp-test-{}-{folder}",
                std::process::id()
            ),
            ..endpoint(dir)
        }
    }

    #[cfg(not(windows))]
    fn own(dir: &Path) -> Endpoint {
        endpoint(dir)
    }

    #[tokio::test]
    async fn both_ends_with_the_key_run_a_call() {
        let (a, b) = tokio::io::duplex(1 << 16);
        let server = tokio::spawn(async move { serve_over(b, &key(7), &Named).await });
        let out = call_over(a, &key(7), "get_device", json!({ "target": "SW1" }), None).await;
        server.await.unwrap();
        assert_eq!(out, Outcome::ok(r#"ran get_device with {"target":"SW1"}"#));
    }

    /// Each refusal that depends on a workspace's switch says where that
    /// switch is, so an assistant can tell the engineer.
    #[test]
    fn refusals_name_the_workspace_switch() {
        for text in [LOCAL_ONLY, NOT_ALLOWED, STATUS_NOT_ALLOWED] {
            assert!(text.contains("This workspace"), "{text}");
        }
    }

    /// The bridge's own switch, as the English catalogue labels it.
    fn bridge_switch_label() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/i18n/en.ts");
        let source = std::fs::read_to_string(&path)
            .expect("the English catalogue")
            .replace("\r\n", "\n");
        let line = source
            .lines()
            .find(|l| l.trim_start().starts_with("'ai.enable':"))
            .expect("the bridge switch's key in the catalogue");
        let value = line.split_once(':').unwrap().1.trim().trim_end_matches(',');
        value.trim_matches('\'').to_string()
    }

    /// Text that sends the engineer to the bridge's switch names it by its
    /// label in the app, and names no particular assistant.
    #[test]
    fn texts_name_the_bridge_switch_as_the_app_labels_it() {
        let label = bridge_switch_label();
        assert!(label.starts_with("Let ") && !label.is_empty(), "{label}");
        for text in [NOT_LISTENING, STALE_PROXY] {
            assert!(text.contains(&label), "{text} should name \"{label}\"");
            assert!(!text.contains("Claude"), "{text}");
        }
    }

    /// While the app's local-only marker is there, the proxy refuses every
    /// call with that reason and never reaches for the app: not even a key
    /// is read. Without it, the same proxy goes on to the app as before.
    #[tokio::test]
    async fn local_only_is_refused_at_the_proxy_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let ep = own(dir.path());
        assert_eq!(ep.local_only_file, dir.path().join("mcp.local-only"));
        std::fs::write(&ep.local_only_file, b"local only\n").unwrap();
        let client = Client { endpoint: ep };
        let out = client
            .call(
                "get_device",
                json!({ "target": "SW1" }),
                Some("an assistant"),
            )
            .await;
        assert!(
            out.is_error && out.text == LOCAL_ONLY && out.text.contains("Local-only mode is on"),
            "{}",
            out.text
        );
        std::fs::remove_file(&client.endpoint.local_only_file).unwrap();
        let out = client.call("get_device", json!({}), None).await;
        assert_eq!(
            out.text, NOT_LISTENING,
            "without the marker: no app here, so not listening"
        );
        // The refusal is written down for the app, the tool and the client
        // named and nothing of what was asked; the call that went on to the
        // app is not.
        let mut taken = Vec::new();
        crate::refusals::take(&client.endpoint.refusals_dir, |t| {
            taken.push(t.clone());
            true
        })
        .unwrap();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].refusals.len(), 1, "{taken:?}");
        let r = &taken[0].refusals[0];
        assert_eq!(
            (r["tool"].as_str(), r["client"].as_str(), r["why"].as_str()),
            (
                Some("get_device"),
                Some("an assistant"),
                Some(crate::refusals::LOCAL_ONLY)
            )
        );
        assert!(!r.to_string().contains("SW1"), "{r}");
    }

    /// Counts the calls that reach it.
    struct Counted(std::sync::atomic::AtomicUsize);
    impl Backend for Counted {
        fn call<'a>(
            &'a self,
            tool: &'a str,
            _arguments: Value,
            _client: Option<&'a str>,
        ) -> BoxFuture<'a, Outcome> {
            Box::pin(async move {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Outcome::ok(format!("ran {tool}"))
            })
        }
    }

    /// A proxy already running follows the marker from one call to the
    /// next, as the app writes it on opening a project of a local-only
    /// workspace and removes it on opening one that is not: while it is
    /// there no call reaches the app, listening or not, and once it is gone
    /// the next one does.
    #[tokio::test]
    async fn a_running_proxy_follows_the_marker_call_by_call() {
        let dir = tempfile::tempdir().unwrap();
        let ep = own(dir.path());
        let app = Arc::new(Counted(std::sync::atomic::AtomicUsize::new(0)));
        let running = listen(ep.clone(), Arc::clone(&app) as Arc<dyn Backend>)
            .await
            .unwrap();
        let client = Client {
            endpoint: ep.clone(),
        };
        assert_eq!(
            client.call("get_device", json!({}), None).await,
            Outcome::ok("ran get_device")
        );
        for round in 0..3 {
            std::fs::write(&ep.local_only_file, b"local only\n").unwrap();
            let out = client.call("get_device", json!({}), None).await;
            assert!(
                out.is_error && out.text == LOCAL_ONLY,
                "round {round}: {}",
                out.text
            );
            assert_eq!(
                app.0.load(std::sync::atomic::Ordering::SeqCst),
                1 + round,
                "round {round}: the refused call never reached the app"
            );
            std::fs::remove_file(&ep.local_only_file).unwrap();
            assert_eq!(
                client.call("get_device", json!({}), None).await,
                Outcome::ok("ran get_device"),
                "round {round}: without the marker the call goes through"
            );
        }
        assert_eq!(app.0.load(std::sync::atomic::Ordering::SeqCst), 4);
        running.stop().await;
    }

    struct Who;
    impl Backend for Who {
        fn call<'a>(
            &'a self,
            _tool: &'a str,
            _arguments: Value,
            client: Option<&'a str>,
        ) -> BoxFuture<'a, Outcome> {
            Box::pin(async move { Outcome::ok(format!("client {}", client.unwrap_or("none"))) })
        }
    }

    #[tokio::test]
    async fn the_clients_name_crosses_with_the_call() {
        let (a, b) = tokio::io::duplex(1 << 16);
        let server = tokio::spawn(async move { serve_over(b, &key(7), &Who).await });
        let out = call_over(
            a,
            &key(7),
            "corelens_status",
            json!({}),
            Some("Claude Code 2.1"),
        )
        .await;
        server.await.unwrap();
        assert_eq!(out, Outcome::ok("client Claude Code 2.1"));
    }

    /// A client can start an `--mcp` from an older install or build while
    /// this window answers: its tool list is its own, and may lack tools
    /// this window has. The status the model is told to read first says
    /// so; a proxy of this same build is not warned.
    #[tokio::test]
    async fn a_proxy_from_another_build_is_named_in_the_status() {
        for (sent, warned) in [
            (None, true),
            (Some("0123456789abcdef"), true),
            (Some(crate::tools::fingerprint()), false),
        ] {
            let (a, b) = tokio::io::duplex(1 << 16);
            let server = tokio::spawn(async move { serve_over(b, &key(7), &Named).await });
            let out = call_with(a, &key(7), "corelens_status", json!({}), None, sent).await;
            server.await.unwrap();
            assert_eq!(
                out.text.contains(STALE_PROXY),
                warned,
                "{sent:?}: {}",
                out.text
            );
            assert!(out.text.starts_with("ran corelens_status"), "{}", out.text);
        }
        let (a, b) = tokio::io::duplex(1 << 16);
        let server = tokio::spawn(async move { serve_over(b, &key(7), &Named).await });
        let out = call_with(a, &key(7), "list_devices", json!({}), None, None).await;
        server.await.unwrap();
        assert!(
            !out.text.contains(STALE_PROXY),
            "only the status carries it"
        );
    }

    #[tokio::test]
    async fn a_server_without_the_key_is_told_nothing() {
        // What a squatter on the pipe name would see.
        let (a, b) = tokio::io::duplex(1 << 16);
        let seen = tokio::spawn(async move {
            let (r, mut w) = tokio::io::split(b);
            let mut r = BufReader::new(r);
            let hello = read_line(&mut r).await.unwrap();
            write_line(&mut w, &json!({ "nonce": hex::encode([1u8; 32]), "proof": hex::encode(proof(&key(9), "server", &hex::decode(hello["nonce"].as_str().unwrap()).unwrap(), &[1u8; 32])) })).await.unwrap();
            // Everything the client sent, to the end of its connection.
            let mut rest = String::new();
            let read =
                tokio::time::timeout(Duration::from_secs(120), r.read_to_string(&mut rest)).await;
            read.expect("the client closes its connection").unwrap();
            (hello, rest)
        });
        let out = call_over(a, &key(7), "get_config", json!({ "target": "SW1" }), None).await;
        assert_eq!(out, Outcome::error(NOT_PROVEN));
        let (hello, rest) = seen.await.unwrap();
        assert!(
            hello.get("tool").is_none() && !rest.contains("get_config") && !rest.contains("SW1"),
            "the request reached a server that had no key: {rest}"
        );
    }

    #[tokio::test]
    async fn a_client_without_the_key_runs_nothing() {
        let (a, b) = tokio::io::duplex(1 << 16);
        let server = tokio::spawn(async move { serve_over(b, &key(7), &Named).await });
        let out = call_over(a, &key(8), "list_devices", json!({}), None).await;
        server.await.unwrap();
        assert!(out.is_error, "{out:?}");
    }

    #[tokio::test]
    async fn the_key_file_is_this_users_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.key");
        let k = write_key(&path).unwrap();
        assert_eq!(read_key(&path).as_deref(), Some(k.as_slice()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let k2 = write_key(&path).unwrap();
        assert_ne!(k, k2, "a new key each start");
    }

    #[tokio::test]
    async fn listening_serves_and_stopping_removes_the_endpoint_and_key() {
        let dir = tempfile::tempdir().unwrap();
        let ep = own(dir.path());
        let client = Client {
            endpoint: ep.clone(),
        };
        assert_eq!(
            client.call("corelens_status", json!({}), None).await,
            Outcome::error(NOT_LISTENING),
            "nothing listening yet"
        );
        let running = listen(ep.clone(), Arc::new(Named)).await.unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&ep.address).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let out = client.call("corelens_status", json!({}), None).await;
        assert_eq!(out, Outcome::ok("ran corelens_status with {}"));
        running.stop().await;
        assert!(!ep.key_file.exists());
        // The clock held from here: it moves only when the call waits on
        // it, so a call that waits for anything (a busy pipe, a handshake,
        // a pause before trying again) shows, however busy the machine.
        tokio::time::pause();
        let start = tokio::time::Instant::now();
        assert_eq!(
            client.call("corelens_status", json!({}), None).await,
            Outcome::error(NOT_LISTENING)
        );
        assert_eq!(
            start.elapsed(),
            Duration::ZERO,
            "an absent app is reported at once, not after a wait"
        );
    }

    /// The Mac App Store's sandbox keeps an app's data under
    /// `~/Library/Containers/<identifier>/Data/Library/Application Support/`,
    /// and a socket named in there has a path longer than a Unix socket's
    /// name may be, whatever the account is called.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_data_folder_with_a_long_path_still_has_a_bridge() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("Library/Containers/com.example.corelens-desktop-ai/Data/Library/Application Support/Corelens Desktop AI");
        std::fs::create_dir_all(&deep).unwrap();
        assert!(
            deep.join("mcp.sock").as_os_str().len() > 104,
            "the folder is as deep as the sandbox's"
        );

        let ep = endpoint(&deep);
        assert!(
            ep.address.len() <= 103,
            "a socket's name fits in 103 bytes on a Mac: {} is {}",
            ep.address,
            ep.address.len()
        );
        assert_eq!(
            ep.key_file,
            deep.join("mcp.key"),
            "the key stays with the app's data"
        );
        let running = listen(ep.clone(), Arc::new(Named))
            .await
            .expect("the bridge listens");
        // The other end works the place out for itself, from the same folder.
        let client = Client {
            endpoint: endpoint(&deep),
        };
        assert_eq!(
            client.call("corelens_status", json!({}), None).await,
            Outcome::ok("ran corelens_status with {}")
        );
        running.stop().await;
        assert!(
            !Path::new(&ep.address).exists(),
            "stopping takes the socket away"
        );
    }

    /// Two data folders never share a socket, one folder always has the
    /// same one, and a folder too long itself is passed over.
    #[cfg(unix)]
    #[test]
    fn the_short_socket_is_named_from_the_data_folder() {
        let long = |who: &str| {
            PathBuf::from(format!("/Users/{who}/Library/Containers/com.example.corelens-desktop-ai/Data/Library/Application Support/Corelens Desktop AI"))
        };
        // A sandboxed Mac app's temporary folder, for an account name of
        // twenty bytes.
        let short = [PathBuf::from(
            "/Users/abcdefghijklmnopqrst/Library/Containers/com.example.corelens-ai/Data/tmp",
        )];
        let a = socket_for(&long("a"), &short);
        assert!(a.starts_with(&short[0]), "{a:?}");
        assert!(a.as_os_str().len() <= SOCKET_PATH_MAX, "{a:?}");
        assert_eq!(a, socket_for(&long("a"), &short));
        assert_ne!(a, socket_for(&long("b"), &short));
        let too_long = PathBuf::from(format!("/{}", "x".repeat(120)));
        let chosen = socket_for(&long("a"), &[too_long.clone(), short[0].clone()]);
        assert!(chosen.starts_with(&short[0]), "{chosen:?}");
        // Nowhere short: the path in the data folder, and the bind's own error.
        assert_eq!(
            socket_for(&long("a"), &[too_long]),
            long("a").join("mcp.sock")
        );
    }

    /// The system's own temporary folder on a Mac is there, is this
    /// account's, and leaves room for the socket's name.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_gives_a_temporary_folder_short_enough_for_the_socket() {
        let folder = macos_temp_folder().expect("confstr gives the folder");
        assert!(folder.is_dir(), "{folder:?}");
        assert!(
            folder.starts_with("/var/folders") || folder.starts_with("/private/var/folders"),
            "{folder:?}"
        );
        let socket = socket_for(
            Path::new(&format!("/{}", "x".repeat(120))),
            &short_folders(),
        );
        assert!(socket.as_os_str().len() <= SOCKET_PATH_MAX, "{socket:?}");
    }

    /// Where the path fits, the socket is where it always was: an app and
    /// an `--mcp` of different versions must find each other.
    #[cfg(unix)]
    #[test]
    fn a_data_folder_with_an_ordinary_path_keeps_its_socket_in_it() {
        let dir = Path::new("/Users/someone/Library/Application Support/Corelens Desktop AI");
        assert_eq!(
            endpoint(dir).address,
            "/Users/someone/Library/Application Support/Corelens Desktop AI/mcp.sock"
        );
    }
}
