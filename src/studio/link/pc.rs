//! Direct computer links. Only a computer explicitly hosting a library accepts
//! streams. Iroh authenticates both endpoint keys, including across relay hops.
use super::*;
use anyhow::Context;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use iroh::{Endpoint, EndpointId, SecretKey, endpoint::presets};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Mutex};
use tokio::time::timeout;

mod edit;
mod library;
mod score;
mod steps;
mod takes;
#[cfg(test)]
mod tests;
mod tools;

#[path = "../../../shared/connect.rs"]
mod wire;
use wire::{ALPN, PREFIX, parse};
const TRANSFER: Duration = Duration::from_secs(120);

#[derive(Serialize, Deserialize)]
struct Device {
    key: [u8; 32],
    host: Option<EndpointId>,
    trusted: Vec<EndpointId>,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Cannot create device key"))?;
    Ok(bytes)
}

fn config() -> Result<PathBuf> {
    ensure!(!cfg!(test), "No device store in tests");
    Ok(std::env::home_dir()
        .context("Home folder unavailable")?
        .join(".vibe/connect.link"))
}

impl Device {
    fn save(&self, path: &Path) -> Result<()> {
        pairing::save_secret(path, serde_json::to_vec(self)?)
    }
    fn secret(&self) -> SecretKey {
        SecretKey::from_bytes(&self.key)
    }
}

struct Host {
    remote: SyncSender<Remote>,
    previews: Arc<Mutex<library::Previews>>,
    jobs: tools::Jobs,
    device: Device,
    path: PathBuf,
    invite: Option<(String, Instant)>,
    library: library::Library,
}
impl Host {
    fn invite(&mut self) -> Result<String> {
        let nonce = random::<16>()?;
        let mut code = self.device.secret().public().as_bytes().to_vec();
        code.extend(nonce);
        self.invite = Some((B64.encode(nonce), Instant::now() + Duration::from_secs(300)));
        Ok(format!("{PREFIX}{}", B64.encode(code)))
    }

    fn authorize(&mut self, peer: EndpointId, ticket: &str) -> Result<()> {
        if self.device.trusted.contains(&peer) {
            return Ok(());
        }
        ensure!(
            self.invite
                .as_ref()
                .is_some_and(|(key, end)| Instant::now() < *end && ticket == key),
            "Pairing expired or this device was unlinked. Copy a fresh code from the host."
        );
        ensure!(
            self.device.trusted.len() < 16,
            "Device limit reached. Remove a device first."
        );
        self.device.trusted.push(peer);
        if let Err(e) = self.device.save(&self.path) {
            self.device.trusted.pop();
            return Err(e);
        }
        self.invite = None;
        Ok(())
    }
}

type Shared = Arc<Mutex<Host>>;

async fn serve(
    conn: iroh::endpoint::Connection,
    host: Shared,
    events: SyncSender<Value>,
) -> Result<()> {
    let peer = conn.remote_id();
    // A paired device keeps its connection and may ask for several things at
    // once. Anyone else gets one short request.
    let streams = Arc::new(tokio::sync::Semaphore::new(8));
    let mut first = true;
    loop {
        let permit = streams.clone().acquire_owned().await?;
        let auth = host.clone();
        let trusted = tokio::task::spawn_blocking(move || {
            auth.lock().unwrap().device.trusted.contains(&peer)
        })
        .await?;
        if !trusted && !first {
            // Leave time to read the answer to a pairing request.
            let _ = timeout(Duration::from_secs(8), conn.closed()).await;
            return Ok(());
        }
        first = false;
        let stream = if trusted {
            conn.accept_bi().await
        } else {
            timeout(Duration::from_secs(8), conn.accept_bi()).await?
        };
        let Ok(stream) = stream else { return Ok(()) };
        let answer = answer(stream, peer, trusted, host.clone(), events.clone());
        let work = async move {
            let _permit = permit;
            let _ = timeout(TRANSFER, answer).await;
        };
        if trusted {
            tokio::spawn(work);
        } else {
            work.await;
        }
    }
}

async fn answer(
    (mut tx, mut rx): (iroh::endpoint::SendStream, iroh::endpoint::RecvStream),
    peer: EndpointId,
    trusted: bool,
    host: Shared,
    events: SyncSender<Value>,
) -> Result<()> {
    // Unpaired devices only get the small handshake. Check permission again at commit.
    let request = rx.read_to_end(if trusted { MAX_BODY } else { 512 }).await?;
    let response = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut msg: Value = serde_json::from_slice(&request)?;
        ensure!(
            msg["type"] == "save"
                || request.len() <= 6_100_000
                || msg["edit"]["kind"] == "take" && request.len() <= 41_000_000,
            "Request too large."
        );
        drop(request);
        let mut h = host.lock().unwrap();
        if msg["type"] == "pair" {
            h.authorize(peer, msg["ticket"].as_str().unwrap_or_default())?;
            let _ = events.try_send(json!({"type":"paired", "count":h.device.trusted.len()}));
            return encode(json!({"type":"result"}));
        }
        ensure!(
            trusted && h.device.trusted.contains(&peer),
            "Device unlinked. Pair again."
        );
        let op = msg["type"].as_str().unwrap_or_default().to_owned();
        let op = op.as_str();
        if matches!(
            op,
            "speech.start" | "speech.cancel" | "speech.status" | "usage" | "rack"
        ) {
            let library = h.library.clone();
            let jobs = h.jobs.clone();
            drop(h);
            let response = match op {
                "usage" => tools::usage(&crate::providers::ledger::Ledger::load())?,
                "rack" => {
                    let (head, p) = library.load(msg["id"].as_str().context("Missing song")?)?;
                    ensure!(
                        head["revision"] == msg["revision"],
                        "The song changed. Reopen the song."
                    );
                    tools::rack(&p, serde_json::from_value(msg["bar"].clone())?)?
                }
                _ => jobs.request(&host, peer, library, &msg)?,
            };
            ensure!(
                host.lock().unwrap().device.trusted.contains(&peer),
                "Device unlinked. Pair again."
            );
            return encode(response);
        }
        let studio = op.starts_with("producer.") || matches!(op, "song.edit" | "song.delete");
        if studio || matches!(op, "preview" | "song" | "score" | "snippet") {
            let library = h.library.clone();
            let previews = h.previews.clone();
            let remote = h.remote.clone();
            let jobs = h.jobs.clone();
            drop(h);
            let id = msg["id"]
                .as_str()
                .context("Missing song identifier")?
                .to_owned();
            match op {
                "preview" => return library.preview(&id, &msg, &previews),
                "snippet" => return library.snippet(&id, &msg),
                "song" => return library.song(&id),
                "score" => return library.execute(&mut msg),
                _ => {}
            }
            library.check(&id)?;
            let recording = if op == "producer.send" {
                tools::attachment(&mut msg)?
            } else {
                None
            };
            let edit = if op == "song.edit" {
                let lyrics = jobs.lyrics(peer, &msg)?;
                let stage = library.prepare_edit(&id, &msg, lyrics.as_deref())?;
                msg["edit"] = Value::Null;
                Some(Arc::new(stage))
            } else {
                None
            };
            // Opening a song restores its threads over a few frames.
            let mut deadline = Instant::now() + Duration::from_secs(10);
            let mut ready = false;
            loop {
                let (reply, rx) = mpsc::sync_channel(1);
                let (songs, song, auth) = (library.clone(), id.clone(), host.clone());
                let commit = host.clone();
                let pending = edit.clone();
                let delete = (op == "song.delete").then(|| msg["revision"].clone());
                remote
                    .try_send(Remote {
                        command: msg.clone(),
                        recording: recording.clone(),
                        reply,
                        expires: deadline,
                        path: library.own(&id),
                        ready,
                        load: Box::new(move || {
                            if let Some(stage) = &pending {
                                let h = commit.try_lock().map_err(|_| {
                                    anyhow::anyhow!("Studio busy. Try again shortly.")
                                })?;
                                ensure!(
                                    h.device.trusted.contains(&peer),
                                    "Device unlinked. Pair again."
                                );
                                return h.library.commit(&song, stage, deadline);
                            }
                            if let Some(revision) = &delete {
                                let head = songs.delete(&song, revision, deadline)?;
                                return Ok((head, Default::default()));
                            }
                            songs.load(&song)
                        }),
                        allowed: Box::new(move || {
                            let h = auth
                                .try_lock()
                                .map_err(|_| anyhow::anyhow!("Studio busy. Try again shortly."))?;
                            ensure!(
                                h.device.trusted.contains(&peer),
                                "Device unlinked. Pair again."
                            );
                            Ok(())
                        }),
                    })
                    .map_err(|_| anyhow::anyhow!("Studio busy. Try again shortly."))?;
                let wait = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait).context("Studio did not respond")? {
                    Err(e) if e.to_string() == super::OPENING && Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(300))
                    }
                    Err(e) if e.to_string() == super::DECODE && !ready => {
                        library.load(&id)?;
                        ready = true;
                        deadline = Instant::now() + Duration::from_secs(10);
                    }
                    result => {
                        let reply = result?;
                        return match edit {
                            Some(stage) => {
                                encode(library.summarize(&id, &reply["song"], &stage.project))
                            }
                            None => encode(reply),
                        };
                    }
                }
            }
        }
        if matches!(op, "list" | "open" | "song.copy") {
            // Reading can take a while. Only writes need everyone to wait.
            let library = h.library.clone();
            drop(h);
            return library.execute(&mut msg);
        }
        let reply = h.library.execute(&mut msg)?;
        if op == "save"
            && let Some(path) = msg["id"].as_str().and_then(|id| h.library.own(id))
        {
            let _ = events.try_send(json!({"type":"changed","path":path}));
        }
        Ok(reply)
    })
    .await?;
    let bytes = response.unwrap_or_else(error);
    tx.write_all(&bytes).await?;
    tx.finish()?;
    // The connection may close as soon as the last byte is on its way.
    let _ = tx.stopped().await;
    Ok(())
}

fn error(e: anyhow::Error) -> Vec<u8> {
    json!({"type":"error","message":e.to_string()})
        .to_string()
        .into_bytes()
}

async fn call(ep: &Endpoint, host: impl Into<iroh::EndpointAddr>, request: &[u8]) -> Result<Value> {
    let conn = timeout(wire::CONNECT_TIMEOUT, ep.connect(host.into(), ALPN)).await??;
    let reply = wire::exchange(&conn, request, None).await;
    conn.close(0u32.into(), b"done");
    reply
}

fn call_remote(
    rt: &tokio::runtime::Runtime,
    ep: &Endpoint,
    host: EndpointId,
    request: &[u8],
) -> Result<Value> {
    let response = rt
        .block_on(timeout_call(ep, host, request))
        .map_err(|_| anyhow::anyhow!(wire::OFFLINE))?;
    if response["type"] == "error" {
        bail!(
            "{}",
            response["message"]
                .as_str()
                .unwrap_or("Check the host computer.")
        );
    }
    Ok(response)
}
async fn timeout_call(ep: &Endpoint, host: EndpointId, request: &[u8]) -> Result<Value> {
    timeout(TRANSFER, call(ep, host, request)).await?
}

impl Link {
    pub(in crate::studio) fn pc_saved() -> bool {
        config().is_ok_and(|p| p.exists())
    }
    pub(in crate::studio) fn restore_pc() -> Option<Result<Self>> {
        let path = config().ok()?;
        if !path.exists() {
            return None;
        }
        Some((|| {
            let device = serde_json::from_slice(&pairing::read_secret(&path)?)?;
            Self::computer(device, None, true)
        })())
    }

    pub(in crate::studio) fn new_pc(code: Option<&str>) -> Result<Self> {
        let pair = code.map(parse).transpose()?;
        let device = Device {
            key: random()?,
            host: pair.as_ref().map(|p| p.0),
            trusted: vec![],
        };
        Self::computer(device, pair.map(|p| p.1), false)
    }

    pub(in crate::studio) fn forget_pc() -> Result<()> {
        let path = config()?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    fn computer(device: Device, ticket: Option<String>, restoring: bool) -> Result<Self> {
        let (commands, rx) = mpsc::sync_channel(1);
        let (remote, inbox) = mpsc::sync_channel(8);
        let (events, out) = mpsc::sync_channel(8);
        let path = config()?;
        thread::Builder::new()
            .name("vibe-connect".into())
            .spawn(move || {
                if let Err(e) = run(path, device, ticket, restoring, rx, &events, remote) {
                    let _ = events.send(json!({"type":"linkFailed","message":e.to_string()}));
                }
            })?;
        Ok(Self {
            url: String::new(),
            code: String::new(),
            restoring,
            desktop: true,
            commands: Arc::new(commands),
            events: out,
            remote: inbox,
            busy: Cell::new(false),
        })
    }
}

fn run(
    path: PathBuf,
    device: Device,
    ticket: Option<String>,
    restoring: bool,
    rx: Receiver<Result<Vec<u8>>>,
    events: &SyncSender<Value>,
    remote: SyncSender<Remote>,
) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?;
    let target = device.host;
    let id = target.unwrap_or_else(|| device.secret().public());
    let ep = rt.block_on(async {
        let mut builder = Endpoint::builder(presets::N0).secret_key(device.secret());
        if target.is_none() {
            builder = builder.alpns(vec![ALPN.to_vec()]);
        }
        if let Ok(url) = std::env::var("VIBE_RELAY_URL") {
            builder = builder.relay_mode(iroh::RelayMode::Custom(
                url.parse::<iroh::RelayUrl>()?.into(),
            ));
        }
        Ok::<_, anyhow::Error>(builder.bind().await?)
    })?;
    if let (Some(host), Some(ticket)) = (target, ticket) {
        call_remote(
            &rt,
            &ep,
            host,
            &encode(json!({"type":"pair","ticket":ticket}))?,
        )?;
    }
    let library = target.is_none().then(library::Library::new).transpose()?;
    if !restoring {
        ensure!(!path.exists(), "Disconnect the existing computer first.");
        device.save(&path)?;
    }
    let count = device.trusted.len();
    let local = if let Some(library) = library {
        let host = Arc::new(Mutex::new(Host {
            device,
            path,
            invite: None,
            remote,
            previews: Default::default(),
            jobs: Default::default(),
            library,
        }));
        let (h, e, tx) = (host.clone(), ep.clone(), events.clone());
        rt.spawn(async move {
            let slots = Arc::new(tokio::sync::Semaphore::new(24));
            while let Some(incoming) = e.accept().await {
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    incoming.refuse();
                    continue;
                };
                let (h, tx) = (h.clone(), tx.clone());
                tokio::spawn(async move {
                    let _permit = permit;
                    if let Ok(Ok(conn)) = timeout(Duration::from_secs(8), incoming).await {
                        let _ = serve(conn, h, tx).await;
                    }
                });
            }
        });
        let jobs = host.lock().unwrap().jobs.clone();
        let library = host.lock().unwrap().library.clone();
        rt.spawn_blocking({
            // The first list reads every song. Have it ready before a phone asks.
            let library = library.clone();
            move || library.list().map(drop)
        });
        rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                jobs.rest();
                library.rest();
            }
        });
        Some(host)
    } else {
        None
    };
    let account = if local.is_some() {
        "This computer"
    } else {
        "Linked computer"
    };
    events.send(json!({
        "type": "hello", "account": account, "uid": format!("pc-{id}"),
        "host": local.is_some(), "count": count
    }))?;
    while let Ok(command) = rx.recv() {
        let result = command.and_then(|bytes| {
            if let Some(host) = &local {
                let mut request = serde_json::from_slice::<Value>(&bytes)?;
                let mut h = host.lock().unwrap();
                if request["type"] == "cancelInvite" {
                    h.invite = None;
                    return Ok(json!({"type":"result"}));
                }
                if request["type"] == "invite" {
                    return Ok(json!({"type":"result","code":h.invite()?}));
                }
                if request["type"] == "list" {
                    let library = h.library.clone();
                    drop(h);
                    let songs = library.list()?;
                    // Paths stay on this computer, which opens its own files.
                    let items = songs.into_iter().map(|(mut song, path)| {
                        song["path"] = json!(path);
                        song
                    });
                    return Ok(json!({"type":"result","items":items.collect::<Vec<_>>()}));
                }
                return Ok(serde_json::from_slice(&h.library.execute(&mut request)?)?);
            }
            call_remote(&rt, &ep, target.unwrap(), &bytes)
        });
        let _ =
            events.send(result.unwrap_or_else(|e| json!({"type":"error","message":e.to_string()})));
    }
    rt.shutdown_background();
    Ok(())
}
