//! Models and engines that Vibe downloads once, the first time they are used.
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

pub struct Asset {
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}
static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .user_agent(concat!("Vibe/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
});

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
/// Downloads to a neighbouring file, continuing where an earlier try stopped,
/// and moves it into place only once its digest matches.
pub fn download(
    asset: &Asset,
    to: &Path,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(u64),
) -> Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&part)?;
    let mut have = file.metadata()?.len();
    if have > asset.size {
        file.set_len(0)?;
        have = 0;
    }
    if have < asset.size {
        let mut request = CLIENT.get(asset.url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let mut reply = request
            .call()
            .context("Could not start the download. Check your connection.")?;
        // A server that ignores the range starts from the beginning.
        if reply.status().as_u16() != 206 {
            file.set_len(0)?;
            have = 0;
        }
        file.seek(SeekFrom::Start(have))?;
        let mut body = reply
            .body_mut()
            .with_config()
            .limit(asset.size - have + 1)
            .reader();
        let mut buffer = vec![0; 256 * 1024];
        loop {
            ensure!(!cancel(), "Cancelled");
            let n = body
                .read(&mut buffer)
                .context("The download stopped. Try again to continue it.")?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n])?;
            have += n as u64;
            progress(have);
        }
    }
    ensure!(
        have == asset.size,
        "The download stopped early. Try again to continue it."
    );
    file.seek(SeekFrom::Start(0))?;
    file.sync_all()?;
    if !verified(asset, &mut file, cancel)? {
        drop(file);
        fs::remove_file(&part)?;
        bail!("The download was damaged. Try again.");
    }
    drop(file);
    fs::rename(&part, to)?;
    Ok(())
}

/// Check the same bytes whether the archive came from disk or the network.
pub fn verified(asset: &Asset, file: &mut fs::File, cancel: &dyn Fn() -> bool) -> Result<bool> {
    if file.metadata()?.len() != asset.size {
        return Ok(false);
    }
    file.rewind()?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        ensure!(!cancel(), "Cancelled");
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    file.rewind()?;
    Ok(hex(hash) == asset.sha256)
}

/// The regular files of a tar archive, each under one flat, plain name.
pub fn unpack(mut tar: impl Read, folder: &Path) -> Result<()> {
    let mut header = [0; 512];
    loop {
        tar.read_exact(&mut header)
            .context("Incomplete engine archive")?;
        if header.iter().all(|b| *b == 0) {
            return Ok(());
        }
        let text = |r: std::ops::Range<usize>| {
            let bytes = &header[r];
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
        };
        let size = u64::from_str_radix(&text(124..136), 8).context("Damaged engine archive")?;
        ensure!(size < 1 << 30, "Damaged engine archive");
        let path = format!("{}/{}", text(345..500), text(0..100));
        // The first folder names the archive. Licenses keep theirs in the name,
        // and nothing may point outside.
        let parts: Vec<_> = path
            .split('/')
            .filter(|s| !matches!(*s, "" | "."))
            .collect();
        let name = match &parts[..] {
            all if all.contains(&"..") => &[],
            [only] => std::slice::from_ref(only),
            [_, inside @ ..] => inside,
            [] => &[],
        };
        let name = name.join("-").replace(['\\', ':'], "-");
        let mut body = (&mut tar).take(size);
        if matches!(header[156], b'0' | 0) && !name.is_empty() {
            let mut file = fs::File::create(folder.join(&name))?;
            ensure!(
                std::io::copy(&mut body, &mut file)? == size,
                "Damaged engine archive"
            );
        } else {
            std::io::copy(&mut body, &mut std::io::sink())?;
        }
        // Libraries find each other by names that point at the versioned file.
        #[cfg(unix)]
        if header[156] == b'2' && !name.is_empty() {
            let to = text(157..257);
            let link = folder.join(&name);
            if !to.is_empty()
                && !matches!(to.as_str(), "." | "..")
                && !to.contains('/')
                && !link.exists()
            {
                std::os::unix::fs::symlink(to, link)?;
            }
        }
        std::io::copy(
            &mut (&mut tar).take(size.next_multiple_of(512) - size),
            &mut std::io::sink(),
        )?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_unpack_flat_and_stay_in_their_folder() -> Result<()> {
        let mut tar = vec![];
        for (name, body) in [
            ("engine/libtranscribe.so", &b"code"[..]),
            ("engine/licenses/ggml/LICENSE", b"MIT"),
            ("./LICENSE", b"Apache"),
            ("../../outside", b"no"),
        ] {
            let mut head = [0_u8; 512];
            head[..name.len()].copy_from_slice(name.as_bytes());
            head[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
            head[156] = b'0';
            tar.extend(head);
            tar.extend(body);
            tar.resize(tar.len().next_multiple_of(512), 0);
        }
        tar.resize(tar.len() + 1024, 0);
        let folder = tempfile::tempdir()?;
        let inside = folder.path().join("in");
        fs::create_dir(&inside)?;
        unpack(&tar[..], &inside)?;
        assert_eq!(fs::read(inside.join("libtranscribe.so"))?, b"code");
        assert_eq!(fs::read(inside.join("licenses-ggml-LICENSE"))?, b"MIT");
        assert_eq!(fs::read_dir(folder.path())?.count(), 1);
        assert_eq!(fs::read(inside.join("LICENSE"))?, b"Apache");
        assert_eq!(fs::read_dir(&inside)?.count(), 3);
        Ok(())
    }
}
