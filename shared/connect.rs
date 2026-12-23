//! Wire format shared by the desktop and phone clients. Session lifetime,
//! connection pooling and persistent storage belong to each client.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use iroh::{EndpointId, endpoint::Connection};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
pub const ALPN: &[u8] = b"vibe/connect/1";
pub const PREFIX: &str = "vibe1-";
pub const OFFLINE: &str = "Host unreachable. Open Vibe on that computer and retry.";
pub const LIMIT: usize = 256 * 1024 * 1024 + 65536;
pub const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(16);

// A code is a host public key and a short-lived, single-use invitation.
// After redemption the guest needs its own private key, never the code.
pub fn parse(code: &str) -> Result<(EndpointId, String)> {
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

pub async fn exchange(
    conn: &Connection,
    body: &[u8],
    progress: Option<&AtomicUsize>,
) -> Result<Value> {
    ensure!(body.len() <= LIMIT, "Request too large.");
    let (mut tx, mut rx) = conn.open_bi().await.context(OFFLINE)?;
    tx.write_all(body).await.context(OFFLINE)?;
    tx.finish().context(OFFLINE)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = rx.read_chunk(128 * 1024).await.context(OFFLINE)? {
        ensure!(bytes.len() + chunk.len() <= LIMIT, "Response too large.");
        bytes.extend_from_slice(&chunk);
        if let Some(count) = progress {
            count.store(bytes.len(), Ordering::Relaxed);
        }
    }
    Ok(serde_json::from_slice(&bytes)?)
}
