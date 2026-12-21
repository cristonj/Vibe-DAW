//! A browser pairing grants access to one Vibe user through their running
//! browser. There are no Firebase, Google or Apple credentials on the desktop.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub(super) struct Pairing {
    pub port: u16,
    pub uid: String,
    key: [u8; 32],
}

pub(super) fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::home_dir()?.join(".vibe/browser.link"))
}

fn random() -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Could not create browser pairing"))?;
    Ok(bytes)
}

impl Pairing {
    pub fn remember(path: &Path, port: u16, uid: &str) -> Result<String> {
        let saved = Self {
            port,
            uid: uid.into(),
            key: random()?,
        };
        save_secret(path, serde_json::to_vec(&saved)?)?;
        Ok(STANDARD.encode(saved.key))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes = read_secret(path)?;
        let pair: Self = serde_json::from_slice(&bytes)?;
        ensure!(pair.port >= 1024 && !pair.uid.is_empty() && pair.uid.len() <= 512);
        Ok(pair)
    }

    fn mac(&self, role: &str, client: &str, server: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("32-byte HMAC key");
        mac.update(format!("vibe-pair-v1|{role}|{}|{client}|{server}", self.port).as_bytes());
        mac
    }

    // No name, UID, file or reusable capability crosses the wire during
    // discovery. Both peers authenticate and derive a fresh per-link bearer
    // before hello. A different service on the old port gets no account data.
    pub fn respond(&self, msg: &Value) -> Result<(Value, String)> {
        let client = msg["nonce"].as_str().context("Missing nonce")?;
        ensure!(STANDARD.decode(client)?.len() == 32);
        let proof = STANDARD.decode(msg["proof"].as_str().context("Missing browser proof")?)?;
        self.mac("browser", client, "")
            .verify_slice(&proof)
            .map_err(|_| anyhow::anyhow!("Unknown browser"))?;
        let server = STANDARD.encode(random()?);
        let tag = |role| STANDARD.encode(self.mac(role, client, &server).finalize().into_bytes());
        let proof = tag("desktop");
        let session = format!("Bearer {}", tag("session"));
        Ok((
            json!({"type":"resume","nonce":server,"proof":proof}),
            session,
        ))
    }
}

#[cfg(windows)]
fn protect(mut bytes: Vec<u8>, lock: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input lives through the call. User-scoped DPAPI owns the
    // successful output until LocalFree. Never prompt during startup.
    unsafe {
        let ok = if lock {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        ensure!(
            ok != 0 && !out.pbData.is_null(),
            "Windows could not unlock this pairing"
        );
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

pub(super) fn save_secret(path: &Path, bytes: Vec<u8>) -> Result<()> {
    let dir = path.parent().context("Missing pairing folder")?;
    fs::create_dir_all(dir)?;
    #[cfg(windows)]
    let bytes = protect(bytes, true)?;
    // NamedTempFile creates a 0600 file on Unix. Refuse a looser mode
    // when reading so the local key can't silently become shared.
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub(super) fn read_secret(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(meta.is_file() && meta.len() <= 8192);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(meta.permissions().mode() & 0o077 == 0);
    }
    let bytes = fs::read(path)?;
    #[cfg(windows)]
    let bytes = protect(bytes, false)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_browser_and_desktop_derive_the_same_session() -> Result<()> {
        // Fixed interop vectors also checked in sync/channel.test.mjs.
        let pair = Pairing {
            uid: "demo".into(),
            port: 40819,
            key: [1; 32],
        };
        let client = STANDARD.encode([2; 32]);
        let server = STANDARD.encode([3; 32]);
        let tag =
            |role, nonce| STANDARD.encode(pair.mac(role, &client, nonce).finalize().into_bytes());
        assert_eq!(
            tag("browser", ""),
            "HnubjXVpi4BpoGqdokZaCTm0fkzLEiu+WHZ9iN1KVE0="
        );
        assert_eq!(
            tag("desktop", &server),
            "PpX+UgHTR9bdMmj1OuyXxB14zmxyXD4SONVuFlzsGlk="
        );
        assert_eq!(
            tag("session", &server),
            "5oFp1ovRZluF9/Ew2AIk20Dm83akiETdTIQy0Of3SV8="
        );
        let request = json!({"nonce":client,"proof":tag("browser","")});
        let (response, bearer) = pair.respond(&request)?;
        let nonce = response["nonce"].as_str().unwrap();
        assert_eq!(response["proof"], tag("desktop", nonce));
        assert_eq!(bearer, format!("Bearer {}", tag("session", nonce)));
        assert_ne!(bearer, pair.respond(&request)?.1);
        assert!(
            pair.respond(&json!({"nonce":server,"proof":tag("browser","")}))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn remembered_device_is_private_local_state() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("link");
        let key = Pairing::remember(&path, 40819, "test-user")?;
        let pair = Pairing::load(&path)?;
        assert_eq!(pair.port, 40819);
        assert_eq!(pair.uid, "test-user");
        assert_eq!(STANDARD.encode(pair.key), key);
        #[cfg(windows)]
        assert!(serde_json::from_slice::<Pairing>(&fs::read(&path)?).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o077, 0);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
            assert!(Pairing::load(&path).is_err());
        }
        fs::write(&path, b"broken")?;
        assert!(Pairing::load(&path).is_err());
        Ok(())
    }
}
