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
#[cfg(test)]
mod tests;

const ALPN: &[u8] = b"vibe/connect/1";
const PREFIX: &str = "vibe1-";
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

// A code is a host public key and a short-lived, single-use invitation.
// After redemption the guest needs its own private key, never the code.
fn parse(code: &str) -> Result<(EndpointId, String)> {
    let raw = code
        .trim()
        .strip_prefix(PREFIX)
        .context("Expected a Vibe pairing code")?;
    ensure!(raw.len() == 64, "Check the complete pairing code.");
    let raw = B64.decode(raw)?;
    Ok((
        EndpointId::from_bytes(raw[..32].try_into()?)?,
        B64.encode(&raw[32..]),
    ))
}

struct Host {
    remote: SyncSender<Remote>,
    previews: Arc<Mutex<library::Previews>>,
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
    let (mut tx, mut rx) = conn.accept_bi().await?;
    // Unpaired devices only get the small handshake. Check permission again at commit.
    let auth = host.clone();
    let trusted =
        tokio::task::spawn_blocking(move || auth.lock().unwrap().device.trusted.contains(&peer))
            .await?;
    let request = rx.read_to_end(if trusted { MAX_BODY } else { 512 }).await?;
    let response = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut msg: Value = serde_json::from_slice(&request)?;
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
        let op = msg["type"].as_str().unwrap_or_default();
        let studio = op.starts_with("producer.") || op == "song.edit";
        if studio || matches!(op, "preview" | "song" | "score" | "snippet") {
            let library = library::Library(h.library.0.clone());
            let previews = h.previews.clone();
            let remote = h.remote.clone();
            drop(h);
            let id = msg["id"]
                .as_str()
                .context("Missing song identifier")?
                .to_owned();
            match op {
                "preview" => return library.preview(&id, &msg["revision"], &previews),
                "snippet" if msg["version"] != "proposal" => {
                    return library.snippet(&id, &msg, None, &previews);
                }
                "song" => return library.song(&id),
                "score" if msg["version"] != "proposal" => return library.execute(&mut msg),
                _ => {}
            }
            library.check(&id)?;
            // Opening a song restores its threads over a few frames.
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let (reply, rx) = mpsc::sync_channel(1);
                let (proposal, project) = mpsc::sync_channel(1);
                let (dir, id, auth) = (library.0.clone(), id.clone(), host.clone());
                let commit = host.clone();
                let edit = (op == "song.edit").then(|| msg.clone());
                remote
                    .try_send(Remote {
                        proposal,
                        command: msg.clone(),
                        reply,
                        expires: deadline,
                        load: Box::new(move || {
                            if let Some(cmd) = &edit {
                                let h = commit.lock().unwrap();
                                ensure!(
                                    h.device.trusted.contains(&peer),
                                    "Device unlinked. Pair again."
                                );
                                return h.library.edit(&id, cmd, deadline);
                            }
                            library::Library(dir.clone()).load(&id)
                        }),
                        allowed: Box::new(move || {
                            auth.lock().unwrap().device.trusted.contains(&peer)
                        }),
                    })
                    .map_err(|_| anyhow::anyhow!("Studio busy. Try again shortly."))?;
                let wait = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait).context("Studio did not respond")? {
                    Err(e) if e.to_string() == super::OPENING && Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(300))
                    }
                    Ok(_) if op == "score" => {
                        let tracks = library::score_tracks(&mut msg)?;
                        return encode(score::ranged(
                            &msg["proposal"],
                            project.try_recv()?,
                            tracks,
                            &msg,
                        )?);
                    }
                    Ok(_) if op == "snippet" => {
                        return library.snippet(
                            msg["id"].as_str().unwrap(),
                            &msg,
                            Some(project.try_recv()?),
                            &previews,
                        );
                    }
                    result => return encode(result?),
                }
            }
        }
        h.library.execute(&mut msg)
    })
    .await?;
    let bytes = response.unwrap_or_else(error);
    tx.write_all(&bytes).await?;
    tx.finish()?;
    let _ = conn.closed().await;
    Ok(())
}

fn error(e: anyhow::Error) -> Vec<u8> {
    json!({"type":"error","message":e.to_string()})
        .to_string()
        .into_bytes()
}

async fn call(ep: &Endpoint, host: impl Into<iroh::EndpointAddr>, request: &[u8]) -> Result<Value> {
    let conn = timeout(Duration::from_secs(16), ep.connect(host.into(), ALPN)).await??;
    let (mut tx, mut rx) = conn.open_bi().await?;
    tx.write_all(request).await?;
    tx.finish()?;
    let bytes = rx.read_to_end(MAX_BODY).await?;
    conn.close(0u32.into(), b"done");
    Ok(serde_json::from_slice(&bytes)?)
}

fn call_remote(
    rt: &tokio::runtime::Runtime,
    ep: &Endpoint,
    host: EndpointId,
    request: &[u8],
) -> Result<Value> {
    let response = rt
        .block_on(timeout_call(ep, host, request))
        .map_err(|_| anyhow::anyhow!("Host unreachable. Open Vibe on that computer and retry."))?;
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
            library,
        }));
        let (h, e, tx) = (host.clone(), ep.clone(), events.clone());
        rt.spawn(async move {
            let slots = Arc::new(tokio::sync::Semaphore::new(8));
            while let Some(incoming) = e.accept().await {
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    incoming.refuse();
                    continue;
                };
                let (h, tx) = (h.clone(), tx.clone());
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = timeout(TRANSFER, async move {
                        let conn = timeout(Duration::from_secs(8), incoming).await??;
                        serve(conn, h, tx).await
                    })
                    .await;
                });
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
