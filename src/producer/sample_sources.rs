//! The provider can select a catalog entry, never a URL, file name or request
//! header. Resolve, verify and decode on the provider worker before playback.
use super::sample_catalog::{RECORDINGS, Recording};
use crate::files::{self, Sample};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    sync::{Arc, LazyLock},
    time::Duration,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_SECONDS: usize = 20;
const GUITAR: &[u8] = include_bytes!("sample_catalog/guitar-e3.wav");

pub(super) static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(45)))
        .timeout_resolve(Some(Duration::from_secs(3)))
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_recv_response(Some(Duration::from_secs(5)))
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .build()
        .into()
});

fn check(cancel: &dyn Fn() -> bool) -> Result<()> {
    ensure!(!cancel(), "Sample request cancelled");
    Ok(())
}

pub(super) fn read(mut from: impl Read, most: usize, cancel: &dyn Fn() -> bool) -> Result<Vec<u8>> {
    let mut buffer = [0; 32 * 1024];
    let mut data = Vec::new();
    loop {
        check(cancel)?;
        let n = from.read(&mut buffer)?;
        if n == 0 {
            return Ok(data);
        }
        ensure!(
            data.len() + n <= most,
            "Sample exceeds {} MiB",
            most / 1024 / 1024
        );
        data.extend_from_slice(&buffer[..n]);
    }
}

fn verified(data: &[u8], item: &Recording) -> bool {
    if data.is_empty() || data.len() > MAX_BYTES {
        return false;
    }
    if item.id.starts_with("vcsl-") {
        // Match Git's pinned blob ID, including the object type and byte count.
        let hash = sha1::Sha1::new()
            .chain_update(format!("blob {}\0", data.len()))
            .chain_update(data);
        format!("{:x}", hash.finalize()) == item.digest
    } else {
        format!("{:x}", Sha256::digest(data)) == item.digest
    }
}

pub(super) fn decode(
    bytes: Vec<u8>,
    seconds: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Arc<Sample>> {
    check(cancel)?;
    // Limit even a compressed source before its sample rate is known. The
    // decoder accepts at most 192 kHz. Check exact duration at its real rate.
    let sample = Sample::decode(bytes, seconds * 192_000)?;
    ensure!(
        sample.frames.len() <= seconds * sample.rate as usize,
        "Sample exceeds {seconds} seconds"
    );
    check(cancel)?;
    Ok(sample)
}

/// A library recording. The few that ring on for longer fade out in time.
fn opening(bytes: Vec<u8>, cancel: &dyn Fn() -> bool) -> Result<Arc<Sample>> {
    check(cancel)?;
    let sample = Sample::decode(bytes, MAX_SECONDS * 192_000)?;
    let most = MAX_SECONDS * sample.rate as usize;
    if sample.frames.len() <= most {
        return Ok(sample);
    }
    let mut frames = sample.frames[..most].to_vec();
    let fade = sample.rate as usize;
    for (i, frame) in frames.iter_mut().rev().take(fade).enumerate() {
        *frame = frame.map(|x| x * i as f32 / fade as f32);
    }
    check(cancel)?;
    Sample::from_frames(frames, sample.rate)
}

fn fetch(item: &Recording, cancel: &dyn Fn() -> bool) -> Result<Vec<u8>> {
    ensure!(
        item.url.starts_with("https://raw.githubusercontent.com/"),
        "Unsupported recording host"
    );
    let mut response = CLIENT
        .get(item.url)
        .header("Accept-Encoding", "identity")
        .call()
        .context("Could not download the recording")?;
    ensure!(
        response.status().as_u16() == 200,
        "Sample download was redirected or incomplete"
    );
    read(response.body_mut().as_reader(), MAX_BYTES, cancel)
}

fn cached(
    item: &Recording,
    root: Option<&Path>,
    cancel: &dyn Fn() -> bool,
    retrieve: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<Arc<Sample>> {
    check(cancel)?;
    let path = root.map(|dir| dir.join(format!("{}.audio", item.digest)));
    if let Some(path) = &path
        && let Ok(meta) = path.symlink_metadata()
        && meta.is_file()
        && meta.len() <= MAX_BYTES as u64
        && let Ok(file) = File::open(path)
        && let Ok(bytes) = read(file, MAX_BYTES, cancel)
        && verified(&bytes, item)
    {
        return opening(bytes, cancel);
    }
    // A corrupt cache entry must not become a playable recording. Replace it
    // only after its pinned replacement passes both checks.
    check(cancel)?;
    let bytes = retrieve()?;
    ensure!(
        verified(&bytes, item),
        "Recording failed its integrity check"
    );
    let sample = opening(bytes.clone(), cancel)?;
    if let (Some(dir), Some(path)) = (root, path)
        && fs::create_dir_all(dir).is_ok()
    {
        // Read-only or full cache storage should not prevent a valid audition.
        let _ = files::atomic(&path, |file| Ok(file.write_all(&bytes)?));
    }
    check(cancel)?;
    Ok(sample)
}

pub(crate) fn load(item: &Recording, cancel: &dyn Fn() -> bool) -> Result<Arc<Sample>> {
    check(cancel)?;
    ensure!(
        RECORDINGS.iter().any(|r| std::ptr::eq(r, item)),
        "Unknown recording"
    );
    if item.id == "guitar-e3" {
        ensure!(
            verified(GUITAR, item),
            "Built-in recording failed its integrity check"
        );
        return opening(GUITAR.to_vec(), cancel);
    }
    let dir = std::env::home_dir().map(|home| home.join(".vibe/samples"));
    cached(item, dir.as_deref(), cancel, || fetch(item, cancel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn entry(id: &str) -> &'static Recording {
        RECORDINGS.iter().find(|r| r.id == id).unwrap()
    }

    #[test]
    fn built_in_guitar_decodes_offline_and_cancellation_stops_chunk_reads() {
        let item = entry("guitar-e3");
        let guitar = load(item, &|| false).unwrap();
        assert!(guitar.peak(0, guitar.frames.len()) > 0.01);
        assert!(load(item, &|| true).is_err());
        let calls = Cell::new(0);
        let cancelled = || {
            calls.set(calls.get() + 1);
            calls.get() == 2
        };
        assert!(read(GUITAR, MAX_BYTES, &cancelled).is_err());
        assert_eq!(calls.get(), 2);
        assert!(cached(item, None, &|| true, || panic!("cancelled download")).is_err());
    }

    #[test]
    fn rechecks_and_repairs_corrupt_cache_only_with_matching_audio() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = Some(tmp.path());
        let item = entry("guitar-e3");
        let path = tmp.path().join(format!("{}.audio", item.digest));
        fs::write(&path, b"corrupt").unwrap();
        assert!(cached(item, dir, &|| false, || Ok(vec![1, 2, 3])).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"corrupt");
        let first = cached(item, dir, &|| false, || Ok(GUITAR.to_vec())).unwrap();
        assert_eq!(fs::read(&path).unwrap(), GUITAR);
        let second = cached(item, dir, &|| false, || panic!("cache miss")).unwrap();
        assert_eq!(second.frames, first.frames);
    }

    #[test]
    fn size_and_duration_caps_apply_even_without_http_headers() {
        let oversize = std::io::repeat(0).take(MAX_BYTES as u64 + 1);
        assert!(read(oversize, MAX_BYTES, &|| false).is_err());
        let mut wav = std::io::Cursor::new(Vec::new());
        let mut writer = hound::WavWriter::new(
            &mut wav,
            hound::WavSpec {
                channels: 1,
                sample_rate: 8000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for _ in 0..=8000 * MAX_SECONDS {
            writer.write_sample(1_i16).unwrap();
        }
        writer.finalize().unwrap();
        assert!(decode(wav.into_inner(), MAX_SECONDS, &|| false).is_err());
    }

    #[test]
    #[ignore = "makes one HTTPS request for a public CC0 recording"]
    fn live_sample_retrieval() {
        let tmp = tempfile::tempdir().unwrap();
        let item = RECORDINGS
            .iter()
            .find(|r| r.id.starts_with("vcsl-") && r.name.starts_with("Bongos"))
            .unwrap();
        let sample = cached(item, Some(tmp.path()), &|| false, || fetch(item, &|| false)).unwrap();
        assert!(sample.peak(0, sample.frames.len()) > 0.01);
    }
}
