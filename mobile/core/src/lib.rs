use anyhow::{Context, Result, ensure};
#[cfg(test)]
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use iroh::{Endpoint, EndpointId, SecretKey, endpoint::Connection, endpoint::presets};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString, c_char},
    fs,
    io::{BufWriter, Cursor, ErrorKind, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{runtime::Runtime, sync::Mutex, time::timeout};

#[path = "../../../shared/connect.rs"]
mod wire;
#[cfg(test)]
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use wire::{ALPN, LIMIT, OFFLINE, parse};
static RT: OnceLock<Runtime> = OnceLock::new();
static CLIENT: Mutex<Option<Endpoint>> = Mutex::const_new(None);
static SESSION: Mutex<Option<(EndpointId, Connection)>> = Mutex::const_new(None);
type Progress = Arc<AtomicUsize>;
static DOWNLOADS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<u64, Progress>>> =
    std::sync::LazyLock::new(Default::default);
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

// Endpoints are cheap handles. Hold the lock only to swap them, so a long
// preview render never blocks Producer polling.
async fn remote(device: &Device, body: &[u8], progress: Option<&Progress>) -> Result<Value> {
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
    // Older hosts serve one request per connection. Only pool after a host opts in.
    let previous = SESSION
        .lock()
        .await
        .as_ref()
        .filter(|(id, c)| *id == ep.id() && c.remote_id() == device.host)
        .map(|(_, c)| c.clone());
    let pooled = previous.is_some();
    if let Some(conn) = previous.filter(|c| c.close_reason().is_none()) {
        match wire::exchange(&conn, body, progress.map(AsRef::as_ref)).await {
            Ok(reply) => return Ok(reply),
            Err(e) => {
                // Never replay a write. The host might have received it before the drop.
                let req: Value = serde_json::from_slice(body)?;
                if !matches!(
                    req["type"].as_str(),
                    Some(
                        "song"
                            | "list"
                            | "score"
                            | "preview"
                            | "snippet"
                            | "producer.thread"
                            | "producer.threads"
                            | "producer.options"
                    )
                ) || conn.close_reason().is_none()
                {
                    return Err(e);
                }
            }
        }
    }
    let conn = timeout(wire::CONNECT_TIMEOUT, ep.connect(addr, ALPN))
        .await
        .context(OFFLINE)?
        .context(OFFLINE)?;
    let reply = wire::exchange(&conn, body, progress.map(AsRef::as_ref)).await?;
    if reply["multiplex"] == true || (pooled && reply.get("items").is_none()) {
        *SESSION.lock().await = Some((ep.id(), conn));
    } else {
        conn.close(0u32.into(), b"done");
    }
    Ok(reply)
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("Invalid path")?)?;
    tmp.write_all(bytes)?;
    tmp.persist(path)?;
    Ok(())
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn wav_header(channels: u16, sample_rate: u32, data_bytes: u32) -> [u8; 44] {
    let block_align = channels * 2;
    let byte_rate = sample_rate * u32::from(block_align);
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36u32.saturating_add(data_bytes)).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    h[32..34].copy_from_slice(&block_align.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

/// Decodes a FLAC preview into a local 16-bit PCM WAV so iOS AVPlayer and
/// MTAudioProcessingTap (metering) always play reliably while keeping transfers small.
fn flac_to_wav(flac: Vec<u8>, out: &mut fs::File) -> Result<()> {
    use symphonia::core::{
        audio::SampleBuffer, codecs::DecoderOptions, errors::Error as SymphoniaError,
        formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
    };
    let mss = MediaSourceStream::new(Box::new(Cursor::new(flac)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("flac");
    let mut probed = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;
    let track = probed
        .format
        .default_track()
        .context("FLAC preview has no audio track")?;
    let track_id = track.id;
    let params = track.codec_params.clone();
    let sample_rate = params.sample_rate.unwrap_or(48_000);
    let mut channels = params.channels.map_or(2u16, |c| c.count() as u16);
    let mut decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
    out.write_all(&[0u8; 44])?;
    let mut writer = BufWriter::new(&mut *out);
    let mut sample_buf: Option<SampleBuffer<i16>> = None;
    let mut data_bytes: u32 = 0;
    loop {
        let packet = match probed.format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = decoder.decode(&packet)?;
        let spec = *decoded.spec();
        channels = spec.channels.count() as u16;
        let capacity = decoded.capacity() as u64;
        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<i16>::new(capacity, spec));
        if buf.capacity() < decoded.frames() * spec.channels.count() {
            *buf = SampleBuffer::<i16>::new(capacity, spec);
        }
        buf.copy_interleaved_ref(decoded);
        for &sample in buf.samples() {
            writer.write_all(&sample.to_le_bytes())?;
            data_bytes = data_bytes.saturating_add(2);
        }
    }
    writer.flush()?;
    drop(writer);
    ensure!(data_bytes > 0, "FLAC preview decoded no audio");
    out.seek(SeekFrom::Start(0))?;
    out.write_all(&wav_header(channels, sample_rate, data_bytes))?;
    out.flush()?;
    Ok(())
}

fn preview(dir: &Path, req: &Value, mut reply: Value) -> Result<Value> {
    if let Some(audio) = reply["audio"].as_str() {
        let id = req["id"].as_str().context("Missing song id")?;
        let rev = reply["revision"].as_str().context("Missing revision")?;
        ensure!(valid(id) && valid(rev), "Invalid preview name");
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
        let incoming = match reply["format"].as_str().unwrap_or("wav") {
            "flac" => "flac",
            "wav" => "wav",
            _ => anyhow::bail!("Unsupported preview format."),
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
        // Decode straight into the atomic file. A long mix can be hundreds of MB.
        let mut tmp = tempfile::NamedTempFile::new_in(&folder)?;
        let mut source = base64::read::DecoderReader::new(audio.as_bytes(), &STANDARD);
        if incoming == "flac" {
            let mut flac = Vec::new();
            source.read_to_end(&mut flac)?;
            flac_to_wav(flac, tmp.as_file_mut())?;
        } else {
            std::io::copy(&mut source, &mut tmp)?;
        }
        tmp.persist(&path)?;
        let mut previous = Vec::new();
        for entry in fs::read_dir(folder)?.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix)
                && (name.ends_with(".wav") || name.ends_with(".flac"))
                && entry.path() != path
            {
                previous.push((entry.metadata()?.modified()?, entry.path()));
            }
        }
        previous.sort_unstable();
        for (_, file) in previous.into_iter().rev().skip(if snippet { 3 } else { 0 }) {
            let _ = fs::remove_file(file);
        }
        reply["format"] = json!("wav");
        reply["path"] = json!(path);
        reply.as_object_mut().unwrap().remove("audio");
    }
    Ok(reply)
}

struct Transfer(u64);
impl Drop for Transfer {
    fn drop(&mut self) {
        DOWNLOADS.lock().unwrap().remove(&self.0);
    }
}

async fn handle(dir: &Path, body: &[u8]) -> Result<Value> {
    let req: Value = serde_json::from_slice(body)?;
    let path = dir.join("connect.json");
    let ok = json!({"type":"result"});
    match req["type"].as_str() {
        Some("core.progress") => {
            let token = req["transfer"].as_u64().context("Missing transfer")?;
            let active = DOWNLOADS.lock().unwrap();
            Ok(
                json!({"type":"result","bytes":active.get(&token).map(|c|c.load(Ordering::Relaxed)).unwrap_or(0)}),
            )
        }
        Some("core.unlink") => {
            let _identity = IDENTITY.write().await;
            let paired = fs::read(&path)
                .ok()
                .and_then(|raw| serde_json::from_slice::<Device>(&raw).ok());
            if let Err(e) = fs::remove_file(path)
                && e.kind() != ErrorKind::NotFound
            {
                return Err(e.into());
            }
            if let Some(device) = paired {
                let folder = dir.join(SecretKey::from_bytes(&device.key).public().to_string());
                let _ = fs::remove_dir_all(folder);
            }
            *SESSION.lock().await = None;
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
            let reply = remote(&device, &pair, None).await?;
            if reply["type"] == "error" {
                return Ok(reply);
            }
            ensure!(reply["type"] == "result", "Invalid pairing response.");
            save(&path, &serde_json::to_vec(&device)?)?;
            Ok(ok)
        }
        _ => {
            let identity = IDENTITY.read().await;
            let device: Option<Device> = match fs::read(&path) {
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
            let op = req["type"].as_str().unwrap_or_default();
            let id = req["id"].as_str().unwrap_or_default();
            // A fresh pairing has its own cache, even for the same host and song.
            let folder = dir.join(SecretKey::from_bytes(&device.key).public().to_string());
            let summary = folder.join(format!("{id}.json"));
            if op == "core.cachedSong" {
                ensure!(valid(id), "Invalid song id");
                let song = fs::read(summary)
                    .ok()
                    .and_then(|data| serde_json::from_slice::<Value>(&data).ok());
                return Ok(json!({"type":"result","song":song}));
            }
            if op == "preview"
                && req["refresh"] != true
                && valid(id)
                && let Some(rev) = req["revision"].as_str().filter(|r| valid(r))
            {
                let file = folder.join("previews").join(format!("{id}-{rev}.wav"));
                if file.is_file() {
                    return Ok(json!({"type":"result","path":file,"revision":rev,"format":"wav"}));
                }
            }
            let transfer = req["transfer"].as_u64().map(Transfer);
            let count = transfer.as_ref().map(|t| {
                let count = Progress::default();
                DOWNLOADS.lock().unwrap().insert(t.0, count.clone());
                count
            });
            let reply = remote(&device, body, count.as_ref()).await?;
            if !matches!(op, "song" | "song.edit" | "preview" | "snippet") {
                return Ok(reply);
            }
            let _identity = IDENTITY.read().await;
            let current: Device = serde_json::from_slice(&fs::read(path)?)?;
            ensure!(current.key == device.key, "This pairing has changed.");
            if matches!(op, "song" | "song.edit") && valid(id) && reply["song"]["id"] == id {
                if op == "song"
                    && req["knownRevision"].is_string()
                    && req["knownRevision"] == reply["song"]["revision"]
                {
                    return Ok(json!({"type":"result","unchanged":true}));
                }
                // Cache failure must not turn an applied edit into an apparent failure.
                if fs::create_dir_all(&folder).is_ok() {
                    let _ = save(&summary, &serde_json::to_vec(&reply["song"])?);
                }
            }
            preview(&folder, &req, reply)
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
