//! Connect uses a computer link by default. The separate legacy browser bridge
//! handles old Firebase accounts and recovery over authenticated loopback.
mod pairing;
mod pc;
use anyhow::{Result, bail, ensure};
use pairing::Pairing;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::HashMap,
    fmt::Write as _,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Weak,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

const ORIGIN: &str = "https://vibedaw.org";
const MAX_CONTROL: usize = 64 * 1024;
const MAX_BODY: usize = 256 * 1024 * 1024 + MAX_CONTROL;
const IDLE: Duration = Duration::from_secs(120);
const SIGN_IN_OR_TRANSFER: Duration = Duration::from_secs(600);
const SOCKET_TIMEOUT: Duration = Duration::from_secs(3);
const HEADER_TIMEOUT: Duration = Duration::from_secs(5);
const BODY_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_secs(12);

type Commands = SyncSender<Result<Vec<u8>>>;

/// A phone request the studio answers on the UI thread.
pub(super) struct Remote {
    pub command: Value,
    pub recording: Option<crate::producer::attachments::File>,
    pub reply: SyncSender<Result<Value>>,
    pub expires: Instant,
    /// The project file, when the song is one of this computer's own.
    pub path: Option<PathBuf>,
    /// The song is decoded, so `load` returns at once.
    pub ready: bool,
    pub load: Box<dyn Fn() -> Result<(Value, crate::model::Project)> + Send>,
    /// Checks the device is still paired just before the studio acts.
    pub allowed: Box<dyn Fn() -> Result<()> + Send>,
}
/// The studio is restoring the song's threads. The host retries shortly.
/// The song is closed here. The host decodes it off the interface, then retries.
pub(super) const DECODE: &str = "Decode the song first.";
pub(super) const OPENING: &str = "Opening the song on the computer. Try again in a moment.";
pub(super) struct Link {
    pub(super) remote: Receiver<Remote>,
    pub(super) url: String,
    pub(super) code: String,
    pub(super) restoring: bool,
    pub(super) desktop: bool,
    commands: Arc<Commands>,
    events: Receiver<Value>,
    busy: Cell<bool>,
}

impl Link {
    pub(super) fn start() -> Result<Self> {
        Self::listen(pairing::path(), None)
    }
    pub(super) fn restore() -> Option<Result<Self>> {
        if let Some(link) = Self::restore_pc() {
            return Some(link);
        }
        let path = pairing::path()?;
        if !path.exists() {
            return None;
        }
        Some(Pairing::load(&path).and_then(|pair| Self::listen(Some(path), Some(pair))))
    }
    pub(super) fn forget() -> Result<()> {
        if let Some(path) = pairing::path()
            && let Err(e) = std::fs::remove_file(path)
            && e.kind() != io::ErrorKind::NotFound
        {
            bail!("Could not forget this browser on disk.");
        }
        Ok(())
    }
    fn listen(path: Option<PathBuf>, pair: Option<Pairing>) -> Result<Self> {
        let restoring = pair.is_some();
        let port = pair.as_ref().map_or(0, |p| p.port);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Could not create a session."))?;
        let mut secret = String::with_capacity(64);
        for byte in bytes {
            write!(secret, "{byte:02x}")?;
        }
        let (tx, commands) = mpsc::sync_channel(1);
        let tx = Arc::new(tx);
        let (events, rx) = mpsc::sync_channel(3); // hello, one answer, bye
        let session = Session {
            host: addr.to_string(),
            authorization: format!("Bearer {secret}"),
            path,
            pair,
            alive: Arc::downgrade(&tx),
            commands,
            events,
            uid: None,
            awaiting: false,
            expires: Instant::now() + SIGN_IN_OR_TRANSFER,
        };
        thread::Builder::new()
            .name("vibe-link".into())
            .spawn(move || session.run(listener))?;
        Ok(Self {
            url: if restoring {
                format!("{ORIGIN}/connect/#resume")
            } else {
                format!("{ORIGIN}/connect/#{}.{secret}", addr.port())
            },
            restoring,
            desktop: false,
            code: secret[..6].to_ascii_uppercase(),
            commands: tx,
            events: rx,
            remote: mpsc::sync_channel(1).1,
            busy: Cell::new(false),
        })
    }

    pub(super) fn send(&self, command: Value) -> Result<()> {
        self.send_with(move || Ok(command))
    }

    pub(super) fn send_with(
        &self,
        build: impl FnOnce() -> Result<Value> + Send + 'static,
    ) -> Result<()> {
        ensure!(
            !self.busy.get(),
            "A project request is already in progress."
        );
        // Never hold the link open while preparing a large project.
        let tx = Arc::downgrade(&self.commands);
        thread::Builder::new()
            .name("vibe-project".into())
            .spawn(move || {
                let result = build().and_then(encode);
                if let Some(tx) = tx.upgrade() {
                    let _ = tx.try_send(result);
                }
            })?;
        self.busy.set(true);
        Ok(())
    }

    pub(super) fn try_recv(&self) -> Result<Value, mpsc::TryRecvError> {
        let event = self.events.try_recv()?;
        if matches!(event["type"].as_str(), Some("result" | "error")) {
            self.busy.set(false);
        }
        Ok(event)
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires built portal and Playwright Chromium"]
fn browser_project_recovery() -> Result<()> {
    use std::process::{Command, Stdio};
    let link = Link::start()?;
    let mut child = Command::new("node")
        .arg("scripts/check-project-link.cjs")
        .stdin(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(link.url.as_bytes())?;
    let receive = || -> Result<Value> {
        let event = link.events.recv_timeout(Duration::from_secs(25))?;
        if event["type"] == "result" {
            link.busy.set(false);
        }
        Ok(event)
    };
    let hello = receive()?;
    ensure!(
        hello["localOnly"] == true && hello["type"] == "hello",
        "Recovery handshake failed"
    );
    link.send(json!({"type":"local"}))?;
    let list = receive()?;
    let songs = list["items"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Expected a list"))?;
    ensure!(
        songs.len() == 1 && songs[0]["id"] == "demo",
        "Browser project ownership filter failed"
    );
    link.send(json!({"type":"open","local":true,"id":"demo","revision":"1000"}))?;
    let mut response = receive()?;
    let (song, old) = crate::files::from_cloud(response["file"].take())?;
    ensure!(
        old && song.name == "demo" && song.bpm == 107.,
        "Incorrect recovered project"
    );
    link.send(json!({"type":"disconnect"}))?;
    ensure!(receive()?["type"] == "bye", "Missing disconnect");
    ensure!(child.wait()?.success(), "Browser fixture failed");
    Ok(())
}

// Stop serialization at the limit, including JSON escapes and metadata.
struct Bounded(Vec<u8>);
impl Write for Bounded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BODY - self.0.len() {
            return Err(io::Error::other("Project too large to sync."));
        }
        if self.0.len() + bytes.len() > self.0.capacity() {
            let growth = bytes.len().max(self.0.capacity().max(1024));
            self.0
                .try_reserve_exact(growth.min(MAX_BODY - self.0.len()))
                .map_err(io::Error::other)?;
        }
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode(command: Value) -> Result<Vec<u8>> {
    let mut body = Bounded(Vec::new());
    serde_json::to_writer(&mut body, &command)?;
    Ok(body.0)
}

struct Session {
    host: String,
    authorization: String,
    path: Option<PathBuf>,
    pair: Option<Pairing>,
    alive: Weak<Commands>,
    commands: Receiver<Result<Vec<u8>>>,
    events: SyncSender<Value>,
    uid: Option<String>,
    awaiting: bool,
    expires: Instant,
}

impl Session {
    fn resuming(&self) -> bool {
        self.pair.is_some() && self.uid.is_none()
    }
    fn run(mut self, listener: TcpListener) {
        // Serial processing keeps at most one poll and one request body in memory.
        while self.alive.strong_count() != 0 && (self.resuming() || Instant::now() < self.expires) {
            match listener.accept() {
                Ok((socket, _)) => {
                    let Ok(mut peer) = Peer::new(socket, self.alive.clone()) else {
                        continue;
                    };
                    let response = match self.exchange(&mut peer) {
                        Ok(response) => response,
                        Err(_) => {
                            let _ = peer.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                            continue;
                        }
                    };
                    if peer.reply(&response).is_err() || response.close {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(if self.resuming() {
                        180
                    } else {
                        30
                    }))
                }
                Err(_) => break,
            }
        }
    }

    fn exchange(&mut self, peer: &mut Peer) -> Result<Response> {
        let mut reader = BufReader::new(peer);
        let limit = if self.awaiting { MAX_BODY } else { MAX_CONTROL };
        let (len, resume) = match request(&mut reader, &self.host, &self.authorization, limit)? {
            Request::Options(private) => {
                return Ok(Response {
                    private,
                    ..Response::default()
                });
            }
            Request::Post(len) => (len, false),
            Request::Resume(len) => {
                ensure!(self.resuming() && len <= 512);
                (len, true)
            }
        };
        reader.get_mut().deadline = Instant::now() + BODY_TIMEOUT;
        let mut body = Vec::new();
        body.try_reserve_exact(len)?;
        body.resize(len, 0);
        reader.read_exact(&mut body)?;
        let message: Value = serde_json::from_slice(&body)?;
        drop(body);
        if resume {
            let Some(pair) = &self.pair else {
                bail!("Unknown browser")
            };
            let (proof, authorization) = pair.respond(&message)?;
            self.authorization = authorization;
            return Ok(Response {
                body: serde_json::to_vec(&proof)?,
                ..Response::default()
            });
        }
        ensure!(len <= MAX_CONTROL || message["type"] == "result");
        self.handle(message)
    }

    fn forget_pairing(&self) {
        // A second running instance may already have paired another browser.
        if let Some(path) = &self.path
            && let Ok(pair) = Pairing::load(path)
            && self.uid.as_ref() == Some(&pair.uid)
            && self.host == format!("127.0.0.1:{}", pair.port)
        {
            let _ = std::fs::remove_file(path);
        }
    }
    fn handle(&mut self, message: Value) -> Result<Response> {
        let kind = message["type"].as_str();
        let close = matches!(kind, Some("bye" | "sleep"));
        let body = match kind {
            Some("hello") => {
                let Some(uid) = message["uid"].as_str() else {
                    bail!("Missing user")
                };
                ensure!(!uid.is_empty() && uid.len() <= 512 && message["account"].is_string());
                let mut response = json!({"type":"ready"});
                if let Some(previous) = &self.uid {
                    ensure!(uid == previous);
                } else {
                    if let Some(pair) = &self.pair {
                        ensure!(uid == pair.uid && message["localOnly"] != true);
                    } else if message["remember"] == true
                        && message["localOnly"] != true
                        && let Some(path) = &self.path
                    {
                        let port = self.host.parse::<std::net::SocketAddrV4>()?.port();
                        if let Ok(key) = Pairing::remember(path, port, uid) {
                            response["pairKey"] = json!(key);
                        }
                    }
                    self.uid = Some(uid.to_owned());
                    self.events.try_send(message)?;
                }
                serde_json::to_vec(&response)?
            }
            Some("poll") if self.uid.is_some() && !self.awaiting => {
                match self.commands.recv_timeout(POLL) {
                    Ok(Ok(command)) => {
                        self.awaiting = true;
                        command
                    }
                    Ok(Err(e)) => {
                        self.events
                            .try_send(json!({"type":"error", "message":e.to_string()}))?;
                        br#"{"type":"wait"}"#.to_vec()
                    }
                    Err(RecvTimeoutError::Timeout) => br#"{"type":"wait"}"#.to_vec(),
                    Err(RecvTimeoutError::Disconnected) => bail!("Studio closed"),
                }
            }
            Some("result" | "error") if self.awaiting => {
                self.events.try_send(message)?;
                self.awaiting = false;
                br#"{"type":"ok"}"#.to_vec()
            }
            // Reloading or closing a tab releases this short-lived session.
            // The authenticated browser can return without signing in again.
            Some("sleep") if self.uid.is_some() => br#"{"type":"ok"}"#.to_vec(),
            Some("forget") if self.uid.is_some() && !self.awaiting => {
                self.forget_pairing();
                br#"{"type":"ok"}"#.to_vec()
            }
            Some("bye") => {
                self.forget_pairing();
                self.events.try_send(message)?;
                br#"{"type":"ok"}"#.to_vec()
            }
            _ => bail!("Unexpected message"),
        };
        self.expires = Instant::now()
            + if self.awaiting {
                SIGN_IN_OR_TRANSFER
            } else {
                IDLE
            };
        Ok(Response {
            body,
            private: false,
            close,
        })
    }
}

enum Request {
    Options(bool),
    Post(usize),
    Resume(usize),
}

fn request(reader: impl BufRead, host: &str, authorization: &str, limit: usize) -> Result<Request> {
    let mut reader = reader.take(16 * 1024);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let preflight = match line.as_str() {
        "OPTIONS /exchange HTTP/1.1\r\n" => true,
        "POST /exchange HTTP/1.1\r\n" => false,
        _ => bail!("Invalid request"),
    };
    let mut headers = HashMap::new();
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        if line == "\r\n" {
            break;
        }
        ensure!(line.ends_with("\r\n"));
        let Some((name, value)) = line[..line.len() - 2].split_once(':') else {
            bail!("Invalid header")
        };
        ensure!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
        ensure!(!value.contains(['\r', '\n', '\0']));
        ensure!(
            headers
                .insert(
                    name.to_ascii_lowercase(),
                    value.trim_matches([' ', '\t']).to_owned()
                )
                .is_none()
        );
    }
    let get = |name: &str| headers.get(name).map(String::as_str);
    ensure!(get("host") == Some(host) && get("origin") == Some(ORIGIN));
    ensure!(get("transfer-encoding").is_none() && get("content-encoding").is_none());
    if preflight {
        ensure!(matches!(get("content-length"), None | Some("0")));
        ensure!(get("access-control-request-method") == Some("POST"));
        let mut names: Vec<_> = get("access-control-request-headers")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .collect();
        names.sort();
        ensure!(names == ["authorization", "content-type"]);
        Ok(Request::Options(
            get("access-control-request-private-network") == Some("true"),
        ))
    } else {
        let resume = get("authorization") == Some("Bearer VibeResume1");
        ensure!(resume || get("authorization") == Some(authorization));
        ensure!(get("content-type") == Some("application/json"));
        let length = get("content-length").unwrap_or_default();
        ensure!(length.bytes().all(|b| b.is_ascii_digit()));
        let length = length.parse()?;
        ensure!((1..=limit).contains(&length));
        Ok(if resume {
            Request::Resume(length)
        } else {
            Request::Post(length)
        })
    }
}

#[derive(Default)]
struct Response {
    body: Vec<u8>,
    private: bool,
    close: bool,
}

// Per-operation timeouts address stalls. The overall deadline also bounds a
// trickle of bytes. Dropping Link disconnects recv_timeout and invalidates alive.
struct Peer {
    socket: TcpStream,
    alive: Weak<Commands>,
    deadline: Instant,
}

impl Peer {
    fn new(socket: TcpStream, alive: Weak<Commands>) -> io::Result<Self> {
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(SOCKET_TIMEOUT))?;
        socket.set_write_timeout(Some(SOCKET_TIMEOUT))?;
        Ok(Self {
            socket,
            alive,
            deadline: Instant::now() + HEADER_TIMEOUT,
        })
    }

    fn check(&self) -> io::Result<()> {
        if self.alive.strong_count() == 0 || Instant::now() >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }

    fn reply(&mut self, response: &Response) -> io::Result<()> {
        let private = if response.private {
            "Access-Control-Allow-Private-Network: true\r\n"
        } else {
            ""
        };
        let head = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\n\
            Access-Control-Allow-Origin: {ORIGIN}\r\nAccess-Control-Allow-Methods: POST\r\n\
            Access-Control-Allow-Headers: authorization, content-type\r\n{private}\
            Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            response.body.len()
        );
        // The studio may have already dropped Link after receiving bye.
        if response.close {
            self.socket.write_all(head.as_bytes())?;
            return self.socket.write_all(&response.body);
        }
        self.write_all(head.as_bytes())?;
        self.write_all(&response.body)
    }
}

impl Read for Peer {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        self.socket.read(buf)
    }
}

impl Write for Peer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.check()?;
        self.socket.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

#[cfg(test)]
impl Link {
    pub(super) fn test_post(&self, body: Value) -> Value {
        let (port, secret) = self
            .url
            .strip_prefix("https://vibedaw.org/connect/#")
            .unwrap()
            .split_once('.')
            .unwrap();
        assert_eq!(secret.len(), 64);
        assert_eq!(self.code, secret[..6].to_ascii_uppercase());
        let host = format!("127.0.0.1:{port}");

        let body = body.to_string();
        let raw = format!(
            "POST /exchange HTTP/1.1\r\nHost: {host}\r\nOrigin: {ORIGIN}\r\n\
                Authorization: Bearer {secret}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let reply = tests::exchange(&host, &raw);
        let (head, payload) = reply.split_once("\r\n\r\n").unwrap();
        if head.starts_with("HTTP/1.1 400") {
            return Value::Null;
        }
        serde_json::from_str(payload).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_save_can_outlast_idle_then_returns_to_the_short_deadline() -> Result<()> {
        let (tx, commands) = mpsc::sync_channel(1);
        let tx = Arc::new(tx);
        let (events, rx) = mpsc::sync_channel(1);
        let start = Instant::now();
        let mut session = Session {
            host: String::new(),
            authorization: String::new(),
            path: None,
            pair: None,
            alive: Arc::downgrade(&tx),
            commands,
            events,
            uid: Some("test".into()),
            awaiting: false,
            expires: start + IDLE,
        };
        tx.try_send(Ok(serde_json::to_vec(&json!({"type":"save"}))?))?;
        session.handle(json!({"type":"poll"}))?;
        assert!(session.expires >= start + Duration::from_secs(600));
        // Simulate the passage of nine minutes while the browser uploads.
        session.expires -= Duration::from_secs(540);
        assert!(session.expires > Instant::now());
        let saved = json!({"type":"result","item":{"id":"desktop-song"}});
        session.handle(saved.clone())?;
        assert_eq!(rx.try_recv()?, saved);
        assert!(!session.awaiting && session.expires <= Instant::now() + IDLE);
        Ok(())
    }
    #[test]
    fn expired_requests_and_dropped_links_stop_socket_io() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let _client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (socket, _) = listener.accept().unwrap();
        let tx = Arc::new(mpsc::sync_channel(1).0);
        let mut peer = Peer::new(socket, Arc::downgrade(&tx)).unwrap();
        peer.check().unwrap();
        peer.deadline = Instant::now();
        assert!(peer.check().is_err());
        peer.deadline = Instant::now() + IDLE;
        drop(tx);
        assert!(peer.check().is_err());
    }

    #[test]
    fn rejects_wrong_authority_credentials_and_framing_before_reading_body() {
        let host = "127.0.0.1:2345";
        let auth = "Bearer example";
        let valid = format!(
            "POST /exchange HTTP/1.1\r\nHost: {host}\r\nOrigin: {ORIGIN}\r\n\
            Authorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {MAX_BODY}\r\n\r\n"
        );
        let parse = |raw: &str| request(raw.as_bytes(), host, auth, MAX_BODY);
        assert!(matches!(parse(&valid), Ok(Request::Post(MAX_BODY))));
        assert!(request(valid.as_bytes(), host, auth, MAX_CONTROL).is_err());
        for invalid in [
            valid.replace(host, "localhost:2345"),
            valid.replace(ORIGIN, "https://vibedaw.org.example"),
            valid.replace(auth, "Bearer example2"),
            valid.replace("/exchange", "/exchange?redirect=1"),
            valid.replace("application/json", "text/plain"),
            valid.replace("Origin:", "ORIGIN: null\r\nOrigin:"),
            valid.replace(
                "Content-Length:",
                "Transfer-Encoding: chunked\r\nContent-Length:",
            ),
            valid.replace("Content-Length:", "Content-Length: 10\r\nContent-Length:"),
            valid.replace("Content-Length:", "Missing:"),
            valid.replace(&MAX_BODY.to_string(), &(MAX_BODY + 1).to_string()),
            valid.replace("POST", &"a".repeat(17000)),
        ] {
            assert!(parse(&invalid).is_err());
        }
    }

    pub(super) fn exchange(host: &str, raw: &str) -> String {
        let mut socket = TcpStream::connect(host).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket.write_all(raw.as_bytes()).unwrap();
        let mut reply = String::new();
        socket.read_to_string(&mut reply).unwrap();
        reply
    }

    #[test]
    fn closing_a_tab_and_declining_browser_storage_have_distinct_outcomes() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("browser.link");
        let hello = json!({"type":"hello","account":"Mock","uid":"paired-user","remember":true});
        let link = Link::listen(Some(path.clone()), None)?;
        assert!(link.test_post(hello.clone())["pairKey"].is_string());
        assert_eq!(link.test_post(json!({"type":"sleep"}))["type"], "ok");
        assert!(path.exists());
        let other = Link::listen(Some(path.clone()), None)?;
        assert!(other.test_post(hello)["pairKey"].is_string());
        assert_eq!(other.test_post(json!({"type":"forget"}))["type"], "ok");
        assert!(!path.exists());
        other.send(json!({"type":"list"}))?;
        assert_eq!(other.test_post(json!({"type":"poll"}))["type"], "list");
        Ok(())
    }

    #[test]
    fn remembered_listener_rejects_unpaired_and_wrong_account_before_hello() -> Result<()> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use hmac::{Hmac, Mac};
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("browser.link");
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let key = STANDARD.decode(Pairing::remember(&path, port, "paired-user")?)?;
        let pair = Pairing::load(&path)?;
        let link = Link::listen(Some(path.clone()), Some(pair))?;
        assert_eq!(link.url, format!("{ORIGIN}/connect/#resume"));
        let host = format!("127.0.0.1:{port}");
        let post = |token: &str, body: Value| {
            let data = body.to_string();
            let raw = format!(
                "POST /exchange HTTP/1.1\r\nHost: {host}\r\nOrigin: {ORIGIN}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}",
                data.len()
            );
            let reply = exchange(&host, &raw);
            serde_json::from_str::<Value>(reply.split_once("\r\n\r\n").unwrap().1)
                .unwrap_or_default()
        };
        let client = STANDARD.encode([1u8; 32]);
        let tag = |role: &str, nonce: &str| {
            let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&key).unwrap();
            mac.update(format!("vibe-pair-v1|{role}|{port}|{client}|{nonce}").as_bytes());
            STANDARD.encode(mac.finalize().into_bytes())
        };
        let hello = json!({"type":"hello","account":"Mock","uid":"paired-user"});
        assert!(post("VibeResume1", hello.clone()).is_null());
        assert!(post("VibeResume1", json!({"nonce":client,"proof":client})).is_null());
        let challenge = post(
            "VibeResume1",
            json!({"nonce":client,"proof":tag("browser","")}),
        );
        let nonce = challenge["nonce"].as_str().unwrap();
        assert_eq!(challenge["proof"], tag("desktop", nonce));
        let token = tag("session", nonce);
        assert!(
            post(
                &token,
                json!({"type":"hello","account":"Mock","uid":"different"})
            )
            .is_null()
        );
        assert!(matches!(link.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert_eq!(post(&token, hello.clone())["type"], "ready");
        assert_eq!(link.try_recv()?, hello);
        assert_eq!(post(&token, json!({"type":"bye"}))["type"], "ok");
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn preflight_only_grants_private_network_to_the_companion() {
        let link = Link::start().unwrap();
        let host = format!(
            "127.0.0.1:{}",
            link.url
                .split_once('#')
                .unwrap()
                .1
                .split_once('.')
                .unwrap()
                .0
        );
        let request = format!(
            "OPTIONS /exchange HTTP/1.1\r\nHost: {host}\r\nOrigin: {ORIGIN}\r\n\
            Access-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: Content-Type,authorization\r\n\
            Access-Control-Request-Private-Network: true\r\n\r\n"
        );
        let reply = exchange(&host, &request);
        assert!(reply.contains("Access-Control-Allow-Private-Network: true\r\n"));
        assert!(reply.contains(&format!("Access-Control-Allow-Origin: {ORIGIN}\r\n")));
        assert!(
            !exchange(&host, &request.replace("true", "false")).contains("Allow-Private-Network")
        );
        for invalid in [
            request.replace(ORIGIN, "null"),
            request.replace("authorization", "authorization,extra"),
            request.replace("POST", "GET"),
        ] {
            assert!(!exchange(&host, &invalid).contains("Access-Control-Allow"));
        }
    }

    #[test]
    fn one_account_and_one_outstanding_command_per_link() {
        let link = Link::start().unwrap();
        let post = |body| link.test_post(body);
        let poll = || post(json!({"type":"poll"}));
        assert!(poll().is_null());
        let hello = json!({"type":"hello", "uid":"mock-user", "account":"Studio"});
        assert_eq!(post(hello.clone())["type"], "ready");
        assert_eq!(post(hello.clone())["type"], "ready");
        assert!(post(json!({"type":"hello", "uid":"someone-else", "account":"Other"})).is_null());
        assert_eq!(link.try_recv().unwrap(), hello);
        assert_eq!(link.try_recv(), Err(mpsc::TryRecvError::Empty));
        let result = json!({"type":"result", "projects":[]});
        assert!(post(result.clone()).is_null());
        let list = json!({"type":"list"});
        link.send(list.clone()).unwrap();
        assert!(link.send(list.clone()).is_err());
        assert_eq!(poll(), list);
        assert!(poll().is_null());
        assert_eq!(post(result.clone())["type"], "ok");
        assert_eq!(link.try_recv().unwrap(), result);
        link.send_with(|| bail!("mock build failure")).unwrap();
        assert_eq!(poll()["type"], "wait");
        assert_eq!(link.try_recv().unwrap()["message"], "mock build failure");
        link.send(json!({"type":"disconnect"})).unwrap();
        assert_eq!(poll()["type"], "disconnect");
        assert_eq!(post(json!({"type":"bye"}))["type"], "ok");
        assert_eq!(link.try_recv().unwrap()["type"], "bye");
        assert_eq!(
            link.events.recv_timeout(Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
