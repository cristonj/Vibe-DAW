use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
};
use iroh::{Endpoint, EndpointId, SecretKey, endpoint::presets};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString, c_char},
    fs,
    io::{ErrorKind, Write},
    path::Path,
    sync::OnceLock,
    time::Duration,
};
use tokio::{runtime::Runtime, sync::Mutex, time::timeout};

const ALPN: &[u8] = b"vibe/connect/1";
const OFFLINE: &str = "Host unreachable. Open Vibe on that computer and retry.";
const LIMIT: usize = 256 * 1024 * 1024 + 65536;
static RT: OnceLock<Runtime> = OnceLock::new();
static CLIENT: Mutex<Option<Endpoint>> = Mutex::const_new(None);
/// Pairing and unlinking replace the device file. Requests only read it.
static IDENTITY: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());
/// One preview write and cleanup at a time.
static PREVIEWS: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(test)]
static DIRECT: OnceLock<iroh::EndpointAddr> = OnceLock::new();

#[derive(Serialize, Deserialize)]
struct Device {
    key: [u8; 32],
    host: EndpointId,
}

fn parse(code: &str) -> Result<(EndpointId, String)> {
    let raw = code
        .trim()
        .strip_prefix("vibe1-")
        .context("Expected a Vibe pairing code.")?;
    ensure!(raw.len() == 64, "Check the complete pairing code.");
    let bytes = B64.decode(raw)?;
    Ok((
        EndpointId::from_bytes(bytes[..32].try_into()?)?,
        B64.encode(&bytes[32..]),
    ))
}

// Endpoints are cheap handles. Hold the lock only to swap them, so a long
// preview render never blocks Producer polling.
async fn remote(device: &Device, body: &[u8]) -> Result<Value> {
    ensure!(body.len() <= LIMIT, "Request too large.");
    let key = SecretKey::from_bytes(&device.key);
    let mut client = CLIENT.lock().await;
    if client.as_ref().map(Endpoint::id) != Some(key.public()) {
        let mut builder = Endpoint::builder(presets::N0).secret_key(key);
        if let Ok(url) = std::env::var("VIBE_RELAY_URL") {
            builder = builder.relay_mode(iroh::RelayMode::Custom(
                url.parse::<iroh::RelayUrl>()?.into(),
            ));
        }
        #[cfg(test)]
        if DIRECT.get().is_some() {
            builder = builder
                .relay_mode(iroh::RelayMode::Disabled)
                .clear_address_lookup();
        }
        *client = Some(builder.bind().await.context(OFFLINE)?);
    }
    let ep = client.clone().context(OFFLINE)?;
    drop(client);
    let addr = iroh::EndpointAddr::from(device.host);
    #[cfg(test)]
    let addr = DIRECT.get().cloned().unwrap_or(addr);
    let conn = timeout(Duration::from_secs(16), ep.connect(addr, ALPN))
        .await
        .context(OFFLINE)?
        .context(OFFLINE)?;
    let (mut tx, mut rx) = conn.open_bi().await.context(OFFLINE)?;
    tx.write_all(body).await.context(OFFLINE)?;
    tx.finish().context(OFFLINE)?;
    let bytes = rx.read_to_end(LIMIT).await.context(OFFLINE)?;
    conn.close(0u32.into(), b"done");
    Ok(serde_json::from_slice(&bytes)?)
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("Invalid path")?)?;
    tmp.write_all(bytes)?;
    tmp.persist(path)?;
    Ok(())
}

fn preview(dir: &Path, req: &Value, mut reply: Value) -> Result<Value> {
    if let Some(audio) = reply["audio"].as_str() {
        let id = req["id"].as_str().context("Missing song id")?;
        let rev = reply["revision"].as_str().context("Missing revision")?;
        ensure!(
            [id, rev].iter().all(|s| !s.is_empty()
                && s.len() <= 64
                && s.bytes().all(|b| b.is_ascii_hexdigit())),
            "Invalid preview name"
        );
        let _write = PREVIEWS.lock().unwrap_or_else(|e| e.into_inner());
        let folder = dir.join("previews");
        fs::create_dir_all(&folder)?;
        // A snippet shares the song revision with the mix and every other
        // audition. Give each render a fresh URL so players can't reuse A for B.
        let snippet = req["type"] == "snippet";
        let prefix = if snippet {
            "snippet-".to_owned()
        } else {
            format!("{id}-")
        };
        let path = if snippet {
            tempfile::Builder::new()
                .prefix(&prefix)
                .suffix(".wav")
                .tempfile_in(&folder)?
                .into_temp_path()
                .keep()?
        } else {
            folder.join(format!("{id}-{rev}.wav"))
        };
        save(&path, &STANDARD.decode(audio)?)?;
        let mut previous = Vec::new();
        for entry in fs::read_dir(folder)?.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".wav") && entry.path() != path {
                previous.push((entry.metadata()?.modified()?, entry.path()));
            }
        }
        previous.sort_unstable();
        for (_, file) in previous.into_iter().rev().skip(if snippet { 3 } else { 0 }) {
            let _ = fs::remove_file(file);
        }
        reply["path"] = json!(path);
        reply.as_object_mut().unwrap().remove("audio");
    }
    Ok(reply)
}

async fn handle(dir: &Path, body: &[u8]) -> Result<Value> {
    let req: Value = serde_json::from_slice(body)?;
    let path = dir.join("connect.json");
    let ok = json!({"type":"result"});
    match req["type"].as_str() {
        Some("core.unlink") => {
            let _identity = IDENTITY.write().await;
            if let Err(e) = fs::remove_file(path)
                && e.kind() != ErrorKind::NotFound
            {
                return Err(e.into());
            }
            *CLIENT.lock().await = None;
            Ok(ok)
        }
        Some("core.pair") => {
            let _identity = IDENTITY.write().await;
            let (host, ticket) = parse(req["code"].as_str().unwrap_or_default())?;
            let mut key = [0; 32];
            getrandom::fill(&mut key).map_err(|e| anyhow::anyhow!("{e}"))?;
            let device = Device { key, host };
            fs::create_dir_all(dir)?;
            let pair = serde_json::to_vec(&json!({"type":"pair","ticket":ticket}))?;
            let reply = remote(&device, &pair).await?;
            if reply["type"] == "error" {
                return Ok(reply);
            }
            ensure!(reply["type"] == "result", "Invalid pairing response.");
            save(&path, &serde_json::to_vec(&device)?)?;
            Ok(ok)
        }
        _ => {
            let identity = IDENTITY.read().await;
            let device: Option<Device> = match fs::read(path) {
                Ok(bytes) => Some(serde_json::from_slice(&bytes)?),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            };
            drop(identity);
            if req["type"] == "core.status" {
                return Ok(
                    json!({"type":"result","paired":device.is_some(),"host":device.map(|d|d.host)}),
                );
            }
            let device = device.context("Pair with a computer first.")?;
            preview(dir, &req, remote(&device, body).await?)
        }
    }
}

/// # Safety
/// Both arguments must point to valid NUL-terminated UTF-8 strings for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vibe_call(dir: *const c_char, request_json: *const c_char) -> *mut c_char {
    let response = std::panic::catch_unwind(|| -> Result<Value> {
        ensure!(
            !dir.is_null() && !request_json.is_null(),
            "Missing argument"
        );
        let dir = Path::new(unsafe { CStr::from_ptr(dir) }.to_str()?);
        let body = unsafe { CStr::from_ptr(request_json) }.to_bytes();
        let rt = RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(2)
                .build()
                .expect("runtime")
        });
        rt.block_on(async {
            timeout(Duration::from_secs(120), handle(dir, body))
                .await
                .context(OFFLINE)?
        })
    })
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Vibe Connect failed.")))
    .unwrap_or_else(|e| json!({"type":"error","message":e.to_string()}));
    CString::new(response.to_string())
        .expect("JSON escapes NUL")
        .into_raw()
}

/// # Safety
/// Pass a pointer returned by vibe_call exactly once, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vibe_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}
#[cfg(test)]
mod tests;
