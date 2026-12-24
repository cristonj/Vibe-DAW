//! The .vibe envelope uses the same JSON fields on disk and in the cloud.
//! Version 1 imports web songs as copies. Version 2 is the desktop baseline.
//! Version 3 protects meter changes, inserts and automation from older readers
//! that would silently drop them. Write version 2 whenever those features are absent.
//! Version 4 likewise protects stretching, channel effects, instruments, tempo
//! maps, takes and timed lyrics. Version 5 introduces an explicit minimum
//! reader and extension metadata. See docs/vibe-format.md.
//! Missing and duplicate IDs are repaired from the original file bytes on disk
//! or the serialized JSON value in the cloud. Keep these inputs distinct.
pub(crate) mod aiff;
pub(crate) mod exchange;
pub(crate) mod flac;
mod name;
pub(crate) mod pdf;
use crate::model::*;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
pub(crate) use name::file_name;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{Cursor, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::SystemTime,
};
use symphonia::core::{
    audio::{Channels, SampleBuffer},
    codecs::DecoderOptions,
    errors::Error,
    formats::FormatOptions,
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

pub(crate) const MAX_FILE: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_FRAMES: usize = 48_000 * 60 * 30;
/// Decoded stereo frames and the original encoded bytes used when saving.
#[derive(Debug)]
pub struct Sample {
    pub rate: u32,
    pub frames: Vec<[f32; 2]>,
    pub(crate) source: Arc<[u8]>,
    source_hash: std::sync::OnceLock<String>,
    audio_hash: std::sync::OnceLock<String>,
    peaks: Vec<f32>,
    top: std::sync::OnceLock<f32>,
}
impl PartialEq for Sample {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
fn max_abs(frames: &[[f32; 2]]) -> f32 {
    frames
        .iter()
        .map(|x| x[0].abs().max(x[1].abs()))
        .fold(0., f32::max)
}
impl Sample {
    // The immutable encoded audio is shared across drafts and checkpoints.
    pub(crate) fn source_hash(&self) -> &str {
        use sha2::{Digest, Sha256};
        self.source_hash
            .get_or_init(|| format!("{:x}", Sha256::digest(&self.source)))
    }
    /// Identity of the decoded stereo audio regardless of container encoding.
    pub(crate) fn audio_hash(&self) -> &str {
        use sha2::{Digest, Sha256};
        self.audio_hash.get_or_init(|| {
            let mut h = Sha256::new();
            h.update(self.rate.to_le_bytes());
            h.update((self.frames.len() as u64).to_le_bytes());
            for f in &self.frames {
                h.update(f[0].to_bits().to_le_bytes());
                h.update(f[1].to_bits().to_le_bytes());
            }
            format!("{:x}", h.finalize())
        })
    }
    pub(crate) fn same_audio(&self, other: &Self) -> bool {
        self.rate == other.rate
            && self.frames.len() == other.frames.len()
            && self.audio_hash() == other.audio_hash()
            && self.frames == other.frames
    }
    pub(crate) fn encoded_len(&self) -> usize {
        self.source.len()
    }
    pub(crate) fn source_bytes(&self) -> Arc<[u8]> {
        self.source.clone()
    }
    /// Decoded PCM + waveform peak memory held in RAM by this sample.
    pub(crate) fn pcm_bytes(&self) -> usize {
        self.frames.len() * std::mem::size_of::<[f32; 2]>()
            + self.peaks.len() * std::mem::size_of::<f32>()
    }
    /// Empty placeholder kept inside archived undo snapshots while their audio
    /// lives compressed or spilled in History's vault. Never reaches playback.
    pub(crate) fn placeholder() -> Arc<Self> {
        static EMPTY: std::sync::OnceLock<Arc<Sample>> = std::sync::OnceLock::new();
        EMPTY
            .get_or_init(|| {
                Arc::new(Self {
                    rate: 48_000,
                    frames: Vec::new(),
                    source: Arc::new([]),
                    source_hash: Default::default(),
                    audio_hash: Default::default(),
                    peaks: Vec::new(),
                    top: Default::default(),
                })
            })
            .clone()
    }
    pub fn peak(&self, start: usize, end: usize) -> f32 {
        if end - start <= 128 {
            return max_abs(&self.frames[start..end]);
        }
        let a = start.div_ceil(64);
        let b = end / 64;
        max_abs(&self.frames[start..a * 64])
            .max(max_abs(&self.frames[b * 64..end]))
            .max(self.peaks[a..b].iter().copied().fold(0., f32::max))
    }
    /// How much taller to draw this recording so quiet ones stay readable.
    /// At most 24 dB, so noise does not look like music.
    pub fn boost(&self) -> f32 {
        let top = *self.top.get_or_init(|| self.peak(0, self.frames.len()));
        (0.94 / top.max(1e-6)).clamp(1., 16.)
    }
    pub fn seconds(&self) -> f32 {
        self.frames.len() as f32 / self.rate as f32
    }
    /// A new project recording from processed audio, stored as 24-bit stereo FLAC.
    /// Levels above full scale are clamped, so trim first.
    #[allow(dead_code)]
    pub(crate) fn from_frames(frames: Vec<[f32; 2]>, rate: u32) -> Result<Arc<Self>> {
        ensure!(!frames.is_empty(), "No audio frames");
        let bytes = flac::encode_frames(&frames, rate, 2, 24)?;
        Self::decode(bytes, frames.len())
    }
    /// Losslessly converts an uncompressed WAV recording to 16-bit or 24-bit FLAC,
    /// preserving the original channel count (never converting stereo to mono) and
    /// verifying every decoded sample bit for bit before accepting the result.
    /// Keeps 32-bit float sources that do not fit 24-bit PCM exactly, as well as
    /// recordings already in a compressed format (FLAC, MP3, OGG, AAC).
    pub(crate) fn lossless_compress(&self) -> Option<Arc<Self>> {
        if self.source.len() < 44 || &self.source[0..4] != b"RIFF" || &self.source[8..12] != b"WAVE"
        {
            return None;
        }
        let spec = hound::WavReader::new(Cursor::new(&*self.source))
            .ok()?
            .spec();
        if !matches!(spec.channels, 1 | 2) {
            return None;
        }
        let (bits, scale, lo, hi) =
            if spec.sample_format == hound::SampleFormat::Int && spec.bits_per_sample <= 16 {
                (16u16, 32_768.0_f32, -32_768_i64, 32_767_i64)
            } else {
                (24u16, 8_388_608.0_f32, -8_388_608_i64, 8_388_607_i64)
            };
        let mut left = Vec::with_capacity(self.frames.len());
        let mut right = (spec.channels == 2).then(|| Vec::with_capacity(self.frames.len()));
        for &[l, r] in &self.frames {
            if spec.channels == 1 && l.to_bits() != r.to_bits() {
                return None;
            }
            let ql = (l * scale).round() as i64;
            if !(lo..=hi).contains(&ql) || (ql as f32 / scale).to_bits() != l.to_bits() {
                return None;
            }
            left.push(ql);
            if let Some(rc) = &mut right {
                let qr = (r * scale).round() as i64;
                if !(lo..=hi).contains(&qr) || (qr as f32 / scale).to_bits() != r.to_bits() {
                    return None;
                }
                rc.push(qr);
            }
        }
        let bytes = flac::encode_pcm(&left, right.as_deref(), self.rate, bits).ok()?;
        if bytes.len() >= self.source.len() {
            return None;
        }
        let back = Self::decode(bytes, self.frames.len()).ok()?;
        if back.rate != self.rate || back.frames.len() != self.frames.len() {
            return None;
        }
        let exact = back
            .frames
            .iter()
            .zip(&self.frames)
            .all(|(a, b)| a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits());
        exact.then_some(back)
    }
    /// Audio for playback only. It has no encoded source and cannot be saved.
    #[allow(dead_code)]
    pub(crate) fn transient(frames: Vec<[f32; 2]>, rate: u32) -> Arc<Self> {
        Arc::new(Self {
            top: Default::default(),
            peaks: frames.chunks(64).map(max_abs).collect(),
            source: Arc::new([]),
            source_hash: Default::default(),
            audio_hash: Default::default(),
            rate,
            frames,
        })
    }
    /// Playback-only excerpt. No waveform peaks or encoded source are needed.
    pub(crate) fn sparse(frames: Vec<[f32; 2]>, rate: u32) -> Arc<Self> {
        Arc::new(Self {
            top: Default::default(),
            peaks: vec![],
            source: Arc::new([]),
            source_hash: Default::default(),
            audio_hash: Default::default(),
            rate,
            frames,
        })
    }
    pub(crate) fn decode(data: Vec<u8>, limit: usize) -> Result<Arc<Self>> {
        Self::decode_channels(data, limit).map(|(sample, _)| sample)
    }
    /// The recording in stereo, and how many channels the file has.
    fn decode_channels(data: Vec<u8>, limit: usize) -> Result<(Arc<Self>, usize)> {
        ensure!(
            !data.is_empty() && data.len() as u64 <= MAX_FILE / 2,
            "Empty or oversized audio"
        );
        let source: Arc<[u8]> = data.into();
        let stream =
            MediaSourceStream::new(Box::new(Cursor::new(source.clone())), Default::default());
        let mut format = symphonia::default::get_probe()
            .format(
                &Hint::new(),
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )?
            .format;
        // Container order isn't a media type. A camera normally writes video first.
        let multitrack = format.tracks().len() > 1;
        let (id, mut decoder) = format
            .default_track()
            .into_iter()
            .chain(format.tracks())
            .find_map(|track| {
                symphonia::default::get_codecs()
                    .make(&track.codec_params, &DecoderOptions::default())
                    .ok()
                    .map(|decoder| (track.id, decoder))
            })
            .context("No supported audio track. For video use MP4 with AAC audio.")?;
        let mut frames = Vec::new();
        let mut rate = 0;
        let mut widest = 0;
        loop {
            let packet = match format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != id {
                continue;
            }
            let audio = decoder.decode(&packet)?;
            let spec = *audio.spec();
            ensure!(
                rate == 0 || rate == spec.rate,
                "Sample rate changed mid-file"
            );
            rate = spec.rate;
            // Ogg Vorbis opens with a packet that only primes the decoder.
            if audio.frames() == 0 {
                continue;
            }
            let channels = spec.channels.count();
            ensure!(
                (8000..=192000).contains(&rate),
                "Use audio from 8 to 192 kHz"
            );
            ensure!(
                (1..=8).contains(&channels),
                "Use audio with 8 channels or fewer"
            );
            ensure!(
                frames.len() + audio.frames() <= limit,
                "{}",
                audio_limit_message(MAX_FRAMES)
            );
            let mut buf = SampleBuffer::<f32>::new(audio.frames() as u64, spec);
            buf.copy_interleaved_ref(audio);
            widest = widest.max(channels);
            let fold = (channels > 2).then(|| fold_weights(spec.channels));
            for f in buf.samples().chunks_exact(channels) {
                ensure!(f.iter().all(|x| x.is_finite()), "Non-finite audio");
                if let Some(weights) = &fold {
                    let side =
                        |k: usize| -> f32 { f.iter().zip(weights).map(|(x, w)| x * w[k]).sum() };
                    frames.push([side(0).clamp(-4., 4.), side(1).clamp(-4., 4.)]);
                    continue;
                }
                frames.push([f[0].clamp(-4., 4.), f[channels - 1].clamp(-4., 4.)]);
            }
        }
        ensure!(!frames.is_empty(), "No audio frames");
        // Never embed unrelated video or alternate tracks in a shared song.
        // Older versions of Vibe cannot open surround sources, so save the stereo.
        if multitrack || widest > 2 {
            return Ok((Self::from_frames(frames, rate)?, widest));
        }
        let sample = Self {
            top: Default::default(),
            peaks: frames.chunks(64).map(max_abs).collect(),
            source,
            source_hash: Default::default(),
            audio_hash: Default::default(),
            rate,
            frames,
        };
        Ok((Arc::new(sample), widest))
    }
}
/// How much of each channel goes to the left and right. The weights of a side
/// add up to one, so the fold cannot clip.
fn fold_weights(channels: Channels) -> Vec<[f32; 2]> {
    const SHARED: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let mut weights: Vec<_> = channels
        .iter()
        .map(|c| match c {
            Channels::FRONT_LEFT => [1., 0.],
            Channels::FRONT_RIGHT => [0., 1.],
            Channels::LFE1 | Channels::LFE2 => [0., 0.],
            Channels::REAR_LEFT
            | Channels::SIDE_LEFT
            | Channels::FRONT_LEFT_CENTRE
            | Channels::REAR_LEFT_CENTRE
            | Channels::FRONT_LEFT_WIDE
            | Channels::FRONT_LEFT_HIGH
            | Channels::TOP_FRONT_LEFT
            | Channels::TOP_REAR_LEFT => [SHARED, 0.],
            Channels::REAR_RIGHT
            | Channels::SIDE_RIGHT
            | Channels::FRONT_RIGHT_CENTRE
            | Channels::REAR_RIGHT_CENTRE
            | Channels::FRONT_RIGHT_WIDE
            | Channels::FRONT_RIGHT_HIGH
            | Channels::TOP_FRONT_RIGHT
            | Channels::TOP_REAR_RIGHT => [0., SHARED],
            _ => [SHARED, SHARED],
        })
        .collect();
    for side in 0..2 {
        let sum: f32 = weights.iter().map(|w| w[side]).sum();
        for w in &mut weights {
            w[side] /= sum.max(1.);
        }
    }
    weights
}
pub fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    ensure!(fs::metadata(path)?.len() <= limit, "File is too large");
    Ok(fs::read(path)?)
}
/// Atomic saves can replace a file with one of the same length in a single
/// filesystem clock tick. Track the file identity as well as its timestamps.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct FileStamp {
    len: u64,
    pub modified: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
}
impl FileStamp {
    pub fn from_metadata(m: &fs::Metadata) -> std::io::Result<Self> {
        Ok(Self {
            len: m.len(),
            modified: m.modified()?,
            created: m.created().ok(),
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (m.dev(), m.ino())
            },
        })
    }
}
pub fn atomic(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    write(tmp.as_file_mut())?;
    tmp.as_file_mut().flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
/// Adds a recording on a new track. Returns a note when its channels were folded.
pub fn add_audio(p: &mut Project, path: &Path, start: f32) -> Result<Option<String>> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let bytes = read_limited(path, MAX_FILE / 2)?;
    let (sample, channels) = Sample::decode_channels(
        bytes,
        MAX_FRAMES.saturating_sub(p.samples.iter().map(|s| s.frames.len()).sum()),
    )?;
    add_sample(p, &name, sample, start)?;
    Ok((channels > 2).then(|| format!("Folded {channels} channels to stereo")))
}
pub(crate) fn audio_minutes(frames: usize) -> f64 {
    frames as f64 / (48_000. * 60.)
}
pub(crate) fn max_audio_minutes() -> f64 {
    audio_minutes(MAX_FRAMES)
}
/// Decoded frames and encoded bytes held by recordings referenced by this song.
/// Recordings kept alive only by undo snapshots are excluded.
pub(crate) fn used_audio(p: &Project) -> (usize, usize) {
    let mut frames = 0usize;
    let mut bytes = 0usize;
    for i in p.used_sample_indices() {
        if let Some(s) = p.samples.get(i) {
            frames = frames.saturating_add(s.frames.len());
            bytes = bytes.saturating_add(s.encoded_len());
        }
    }
    (frames, bytes)
}
pub(crate) fn audio_limit_message(used_frames: usize) -> String {
    let used = audio_minutes(used_frames).min(max_audio_minutes());
    format!(
        "This song has {used:.1} of {:.0} minutes of recorded audio",
        max_audio_minutes()
    )
}
pub(crate) fn file_limit_message(used_bytes: usize) -> String {
    let used_mb = used_bytes as f64 / (1024. * 1024.);
    let cap_mb = MAX_FILE as f64 / (1024. * 1024.);
    format!(
        "This song has reached the {cap_mb:.0} MiB project file size limit ({used_mb:.0} MiB of audio)"
    )
}
pub(crate) fn check_audio_room(p: &Project, extra_frames: usize, extra_bytes: usize) -> Result<()> {
    let (used_frames, used_bytes) = used_audio(p);
    let total_frames = used_frames.saturating_add(extra_frames);
    ensure!(
        total_frames <= MAX_FRAMES,
        "{}",
        audio_limit_message(used_frames)
    );
    let max_encoded = (MAX_FILE as usize * 3 / 4).saturating_sub(1024 * 1024);
    let total_bytes = used_bytes.saturating_add(extra_bytes);
    ensure!(
        total_bytes < max_encoded,
        "{}",
        file_limit_message(total_bytes)
    );
    Ok(())
}
/// Adds a sample or returns the index of an identical recording already in the pool.
pub(crate) fn push_or_reuse(p: &mut Project, sample: Arc<Sample>) -> usize {
    if let Some(i) = p.samples.iter().position(|s| s.same_audio(&sample)) {
        return i;
    }
    p.samples.push(sample);
    p.samples.len() - 1
}

pub(crate) fn add_sample(
    p: &mut Project,
    name: &str,
    sample: Arc<Sample>,
    start: f32,
) -> Result<()> {
    let reused = p.samples.iter().position(|s| s.same_audio(&sample));
    if reused.is_none() {
        check_audio_room(p, sample.frames.len(), sample.encoded_len())?;
    }
    let mut t = Track::new(name, Sound::Audio);
    let clock = p.clock();
    let mut clip = Clip::new(
        name,
        start,
        (clock.beat(clock.seconds(start as f64) + sample.seconds() as f64) as f32 - start)
            .max(0.01),
    );
    let index = reused.unwrap_or_else(|| {
        p.samples.push(sample);
        p.samples.len() - 1
    });
    clip.sample = Some(index);
    t.clips.push(clip);
    p.tracks.push(t);
    if let Err(e) = p.validate() {
        p.tracks.pop();
        if reused.is_none() {
            p.samples.pop();
        }
        return Err(e);
    }
    Ok(())
}
const FORMAT: &str = "vibe-project";
const WEB: u32 = 1;
const DESKTOP: u32 = 2;
const EXTENDED: u32 = 3;
const MODERN: u32 = 4;
const COMPATIBLE: u32 = 5;
const EXPANDED: u32 = 6;

#[derive(Serialize, Deserialize)]
struct Document {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min_reader: Option<u32>,
    project: Project,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    insert_ids: Vec<Vec<crate::model::ObjectId>>,
    samples: Vec<String>,
}
/// Where the names of sampler recordings go. Zones refuse fields they don't
/// know, so an older Vibe could not open a song that keeps them there.
const NAMES: &str = "org.vibedaw.recording-names";
pub(crate) fn pack_names(p: &mut Project) {
    let mut kept = serde_json::Map::new();
    for t in p.tracks.iter_mut() {
        let named = |s: &crate::model::Sampler| s.zones.iter().any(|z| !z.name.is_empty());
        if !t.sampler.as_deref().is_some_and(named) {
            continue;
        }
        let id = format!("{:016x}", t.id.0);
        let zones = t.sampler.iter_mut().flat_map(|s| &mut s.zones);
        let names = zones.map(|z| std::mem::take(&mut z.name).into()).collect();
        kept.insert(id, Value::Array(names));
    }
    if !kept.is_empty() {
        Arc::make_mut(p.extensions.get_or_insert_default()).insert(NAMES.into(), kept.into());
    }
}
pub(crate) fn unpack_names(p: &mut Project) {
    let Some(all) = &mut p.extensions else { return };
    let Some(kept) = all.get(NAMES).cloned() else {
        return;
    };
    Arc::make_mut(all).remove(NAMES);
    if all.is_empty() {
        p.extensions = None;
    }
    for t in p.tracks.iter_mut() {
        let names = kept
            .get(format!("{:016x}", t.id.0))
            .and_then(Value::as_array);
        // An older Vibe may have added or removed a recording since.
        if let (Some(names), true) = (names, t.sampler.is_some())
            && let Some(s) = &mut t.sampler
            && s.zones.len() == names.len()
        {
            for (z, name) in s.zones.iter_mut().zip(names) {
                z.name = name.as_str().unwrap_or_default().chars().take(60).collect();
            }
        }
    }
}
fn header(p: &Project) -> Result<Document> {
    p.validate()?;
    let version = if p.needs_v6() {
        EXPANDED
    } else if p.needs_v5() {
        COMPATIBLE
    } else if p.modern() {
        MODERN
    } else if p.meter != MeterMap::default()
        || p.tracks
            .iter()
            .any(|t| !t.inserts.is_empty() || !t.automation.is_empty())
    {
        EXTENDED
    } else {
        DESKTOP
    };
    let mut project = p.clone();
    pack_names(&mut project);
    Ok(Document {
        format: FORMAT.into(),
        version,
        min_reader: (version >= COMPATIBLE).then_some(version),
        insert_ids: if p.tracks.iter().any(|t| !t.inserts.is_empty()) {
            p.tracks
                .iter()
                .map(|t| t.inserts.iter().map(|s| s.id).collect())
                .collect()
        } else {
            vec![]
        },
        project,
        samples: Vec::new(),
    })
}

pub fn cloud_file(p: &Project) -> Result<Value> {
    let mut doc = header(p)?;
    doc.samples = p
        .samples
        .iter()
        .map(|s| STANDARD.encode(&s.source))
        .collect();
    Ok(serde_json::to_value(doc)?)
}

pub(crate) fn read_cover(path: &Path) -> Result<(&'static str, Vec<u8>)> {
    use std::io::Read;
    let mut data = Vec::new();
    File::open(path)?.take(1 << 24).read_to_end(&mut data)?;
    ensure!(
        data.len() < (1 << 24) - 64,
        "Choose a cover smaller than 16 MB"
    );
    let mime = match image::guess_format(&data)? {
        image::ImageFormat::Png => "image/png",
        image::ImageFormat::Jpeg => "image/jpeg",
        _ => anyhow::bail!("Choose a PNG or JPEG cover"),
    };
    Ok((mime, data))
}

/// Deduplicates recordings with identical decoded audio (preferring the smaller
/// encoding) and losslessly converts uncompressed WAV recordings to FLAC in
/// parallel, preserving channel count and verifying every sample bit for bit.
pub(crate) fn optimize_samples(p: &mut Project) -> bool {
    if p.samples.is_empty() {
        return false;
    }
    let mut changed = false;
    // 1. Merge identical recordings, preferring the smallest encoding.
    let mut unique: Vec<Arc<Sample>> = Vec::with_capacity(p.samples.len());
    let mut remap: Vec<usize> = Vec::with_capacity(p.samples.len());
    for s in &p.samples {
        if let Some(pos) = unique.iter().position(|u| u.same_audio(s)) {
            if s.encoded_len() < unique[pos].encoded_len() {
                unique[pos] = s.clone();
            }
            remap.push(pos);
            changed = true;
        } else {
            remap.push(unique.len());
            unique.push(s.clone());
        }
    }
    if changed {
        for r in p.sample_refs() {
            if let Some(&new_i) = remap.get(*r) {
                *r = new_i;
            }
        }
        p.samples = unique;
    }
    // 2. Losslessly compress convertible WAV recordings in parallel.
    let converted = crate::parallel::map(p.samples.clone(), |s| {
        s.lossless_compress()
            .map(|c| (true, c))
            .unwrap_or((false, s))
    });
    for (slot, (was_converted, sample)) in p.samples.iter_mut().zip(converted) {
        if was_converted {
            *slot = sample;
            changed = true;
        }
    }
    changed
}

/// Writes `image` to `path` after verifying `check`. When `backup_dir` is set
/// and `path` already exists, copies the previous file to a durable recovery
/// backup first and removes it only after the new file reloads with identical
/// decoded audio.
pub(crate) fn save_with_backup(
    image: &SaveImage,
    p: &Project,
    path: &Path,
    backup_dir: Option<&Path>,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let backup = if let Some(dir) = backup_dir.filter(|_| path.is_file()) {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let mut orig = File::open(path)?;
        std::io::copy(&mut orig, tmp.as_file_mut())?;
        tmp.as_file_mut().flush()?;
        tmp.as_file().sync_all()?;
        Some(tmp)
    } else {
        None
    };
    image.write(path, check)?;
    if let Some(bak) = backup {
        let verified = load(path).ok().is_some_and(|(reloaded, _)| {
            reloaded.samples.len() == p.samples.len()
                && reloaded
                    .samples
                    .iter()
                    .zip(&p.samples)
                    .all(|(a, b)| a.same_audio(b))
        });
        if !verified {
            let _ = atomic(path, |out| {
                let mut orig = File::open(bak.path())?;
                std::io::copy(&mut orig, out)?;
                Ok(())
            });
            bail!("Converted project failed reload verification; kept the previous file.");
        }
    }
    Ok(())
}

/// Adopts verified converted/deduplicated samples back into the live project so
/// subsequent saves do not re-convert them and clean projects stay clean.
pub(crate) fn adopt_optimized(target: &mut Project, original: &Project, saved: &Project) {
    if *target == *original {
        *target = saved.clone();
        return;
    }
    for s in &mut target.samples {
        if let Some(better) = saved
            .samples
            .iter()
            .find(|n| n.same_audio(s) && n.encoded_len() < s.encoded_len())
        {
            *s = better.clone();
        }
    }
}

pub fn save(p: &Project, path: &Path) -> Result<()> {
    save_checked(p, path, || Ok(()))
}
pub(crate) fn save_checked(
    p: &Project,
    path: &Path,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    SaveCache::default().prepare(p)?.write(path, check)
}

/// Only the autosave worker retains this cache between writes. Weak keys
/// never keep a deleted recording alive. Limit retained base64 to 128 MiB.
#[derive(Default)]
pub(crate) struct SaveCache {
    entries: std::collections::HashMap<usize, (std::sync::Weak<[u8]>, Arc<String>)>,
}
pub(crate) struct SaveImage {
    prefix: Vec<u8>,
    tail: &'static [u8],
    samples: Vec<Arc<String>>,
}
impl SaveCache {
    pub(crate) fn prepare(&mut self, p: &Project) -> Result<SaveImage> {
        let doc = header(p)?;
        // Keep legacy byte streams exact, including their history digests.
        // Format the editable metadata separately from the large audio payload.
        let pretty = doc.version >= COMPATIBLE;
        let mut prefix = if pretty {
            serde_json::to_vec_pretty(&doc)?
        } else {
            serde_json::to_vec(&doc)?
        };
        // "samples" is the last field. Standard base64 never needs JSON escaping.
        let tail: &[u8] = if pretty { b"]\n}" } else { b"]}" };
        ensure!(prefix.ends_with(tail), "Invalid project header");
        prefix.truncate(prefix.len() - tail.len());
        self.entries.retain(|_, (key, _)| key.strong_count() != 0);
        let mut bytes = self.entries.values().map(|(_, s)| s.len()).sum::<usize>();
        let mut samples = Vec::with_capacity(p.samples.len());
        let mut size = prefix.len() + tail.len();
        for sample in &p.samples {
            // The weak reference prevents address reuse until removal.
            let key = sample.source.as_ptr() as usize;
            let encoded = if let Some((_, text)) = self.entries.get(&key) {
                text.clone()
            } else {
                let text = Arc::new(STANDARD.encode(&sample.source));
                if bytes + text.len() <= 128 << 20 {
                    bytes += text.len();
                    self.entries
                        .insert(key, (Arc::downgrade(&sample.source), text.clone()));
                }
                text
            };
            size += encoded.len() + 2 + usize::from(!samples.is_empty());
            ensure!(size as u64 <= MAX_FILE, "Project exceeds 256 MiB");
            samples.push(encoded);
        }
        ensure!(size as u64 <= MAX_FILE, "Project exceeds 256 MiB");
        Ok(SaveImage {
            prefix,
            tail,
            samples,
        })
    }
}
impl SaveImage {
    /// The digest of the file this writes.
    pub(crate) fn digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new_with_prefix(&self.prefix);
        for (i, s) in self.samples.iter().enumerate() {
            hash.update(if i > 0 { ",\"" } else { "\"" });
            hash.update(s.as_bytes());
            hash.update("\"");
        }
        format!("{:x}", hash.chain_update(self.tail).finalize())
    }
    pub(crate) fn write(&self, path: &Path, check: impl FnOnce() -> Result<()>) -> Result<()> {
        atomic(path, |f| {
            let mut writer = std::io::BufWriter::with_capacity(128 * 1024, f);
            writer.write_all(&self.prefix)?;
            for (i, s) in self.samples.iter().enumerate() {
                if i > 0 {
                    writer.write_all(b",")?;
                }
                writer.write_all(b"\"")?;
                writer.write_all(s.as_bytes())?;
                writer.write_all(b"\"")?;
            }
            writer.write_all(self.tail)?;
            writer.flush()?;
            check()
        })
    }
}
pub fn load(path: &Path) -> Result<(Project, bool)> {
    from_bytes(&read_limited(path, MAX_FILE)?)
}
#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
    #[serde(default)]
    min_reader: Option<u32>,
}
pub(crate) fn from_bytes(data: &[u8]) -> Result<(Project, bool)> {
    restore(
        serde_json::from_slice(data)?,
        data,
        &mut serde_json::Deserializer::from_slice(data),
    )
}

pub fn from_cloud(value: Value) -> Result<(Project, bool)> {
    let header = Header::deserialize(&value)?;
    let data = serde_json::to_vec(&value)?;
    restore(header, &data, value)
}

fn restore<'de>(
    header: Header,
    bytes: &[u8],
    input: impl serde::Deserializer<'de, Error = serde_json::Error>,
) -> Result<(Project, bool)> {
    ensure!(header.format == FORMAT, "Not a Vibe project");
    let version = header.version;
    let imported = version == WEB;
    let floor = header.min_reader.unwrap_or(version);
    ensure!(
        floor <= EXPANDED,
        "This song requires Vibe file reader {floor}. Update Vibe to open it safely."
    );
    ensure!(floor <= version, "Invalid Vibe reader version");
    let mut project = match version {
        WEB => legacy(Value::deserialize(input)?)?,
        DESKTOP | EXTENDED | MODERN => restore_document(Document::deserialize(input)?)?,
        COMPATIBLE.. => {
            ensure!(
                header
                    .min_reader
                    .is_some_and(|m| (COMPATIBLE..=EXPANDED).contains(&m)),
                "Missing or invalid Vibe compatibility information"
            );
            // Future writers can opt into this reader only when the core is
            // lossless. Opaque data belongs in project.extensions.
            let mut unknown = None;
            let doc: Document = serde_ignored::deserialize(input, |path| {
                unknown.get_or_insert_with(|| path.to_string());
            })?;
            if let Some(field) = unknown {
                bail!("Update Vibe to keep the unsupported field {field} when saving.");
            }
            restore_document(doc)?
        }
        _ => bail!("Unsupported Vibe file version {version}"),
    };
    project.validate()?;
    compact(&mut project);
    project.identify(bytes, imported);
    Ok((project, imported))
}

fn restore_document(d: Document) -> Result<Project> {
    let mut p = d.project;
    unpack_names(&mut p);
    if d.version >= COMPATIBLE && !d.insert_ids.is_empty() {
        ensure!(
            d.insert_ids.len() == p.tracks.len()
                && p.tracks
                    .iter()
                    .zip(&d.insert_ids)
                    .all(|(t, ids)| t.inserts.len() == ids.len()),
            "Plug-in IDs do not match the track inserts"
        );
    }
    for (t, ids) in p.tracks.iter_mut().zip(d.insert_ids) {
        for (s, id) in t.inserts.iter_mut().zip(ids) {
            s.id = id
        }
    }
    let left = AtomicUsize::new(MAX_FRAMES);
    let decoded = crate::parallel::map(d.samples, |encoded| {
        let s = Sample::decode(STANDARD.decode(encoded)?, left.load(Relaxed))?;
        left.try_update(Relaxed, Relaxed, |n| n.checked_sub(s.frames.len()))
            .map_err(|_| anyhow::anyhow!("Project audio limit reached"))?;
        Ok(s)
    });
    p.samples = decoded.into_iter().collect::<Result<_>>()?;
    Ok(p)
}

/// A deleted recording must not travel with a subsequently shared session.
pub fn compact(p: &mut Project) {
    if p.samples.is_empty() {
        return;
    }
    let mut ids = vec![None; p.samples.len()];
    let mut samples = vec![];
    let pool = std::mem::take(&mut p.samples);
    for i in p.sample_refs() {
        *i = *ids[*i].get_or_insert_with(|| {
            samples.push(pool[*i].clone());
            samples.len() - 1
        });
    }
    p.samples = samples;
}
fn number(v: &Value, k: &str, default: f32) -> f32 {
    v[k].as_f64().map_or(default, |n| n as f32)
}
fn items(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn string<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
// Import data only. JavaScript DSP and online sample references are never executed or fetched.
fn legacy(root: Value) -> Result<Project> {
    let v = &root["project"];
    ensure!(
        v["tracks"].is_array() && v["bpm"].is_number(),
        "Invalid web project"
    );
    let mut p = Project {
        name: string(v, "name").into(),
        bpm: number(v, "bpm", 100.).clamp(30., 300.),
        swing: number(v, "swing", 0.).clamp(0., 1.),
        key: format!(
            "{} {}",
            string(&v["key"], "root"),
            string(&v["key"], "scale").replace('_', " ")
        )
        .trim()
        .to_owned(),
        master_db: number(&v["master"], "volumeDb", 0.).clamp(-60., 12.),
        repeat: v["loop"]["enabled"] == true,
        loop_start: number(&v["loop"], "start", 0.),
        loop_end: number(&v["loop"], "end", 16.),
        ..Project::default()
    };
    if !p.repeat || p.loop_start < 0. || p.loop_end < p.loop_start + 0.25 || p.loop_end > MAX_BEATS
    {
        p.loop_start = 0.;
        p.loop_end = 16.;
    }
    let mut ids = std::collections::HashMap::new();
    let mut left = MAX_FRAMES;
    for s in items(&root["samples"]) {
        let id = string(&s["meta"], "id");
        if items(&v["tracks"])
            .iter()
            .any(|t| items(&t["clips"]).iter().any(|c| c["sampleId"] == id))
        {
            // Preserve the rest of a legacy session when an old or missing codec cannot be read.
            let Some(sample) = STANDARD
                .decode(string(s, "data"))
                .ok()
                .and_then(|source| Sample::decode(source, left).ok())
            else {
                continue;
            };
            left -= sample.frames.len();
            ids.insert(id, p.samples.len());
            p.samples.push(sample);
        }
    }
    for old in items(&v["tracks"]) {
        let preset = string(&old["instrument"], "preset").to_ascii_lowercase();
        let sound = match string(old, "kind") {
            "drums" => Sound::Drums,
            "audio" => Sound::Audio,
            _ if preset.contains("bass") => Sound::Bass,
            _ if preset.contains("pad") || preset.contains("string") => Sound::Pad,
            _ if preset.contains("pluck") || preset.contains("guitar") => Sound::Pluck,
            _ if preset.contains("lead") => Sound::Lead,
            _ => Sound::Keys,
        };
        let mut t = Track::new(string(old, "name"), sound);
        t.volume_db = number(old, "volumeDb", -6.).clamp(-60., 12.);
        t.pan = number(old, "pan", 0.).clamp(-1., 1.);
        t.mute = old["mute"] == true;
        t.solo = old["solo"] == true;
        for oc in items(&old["clips"]) {
            let mut c = Clip::new(
                string(oc, "name"),
                number(oc, "start", 0.),
                number(oc, "length", 4.).max(0.01),
            );
            c.muted = oc["muted"] == true;
            if oc["type"] == "audio" {
                let Some(&idx) = ids.get(string(oc, "sampleId")) else {
                    p.cues.push(Cue::new(
                        c.start,
                        format!("Missing web audio Â· {} / {}", t.name, c.name),
                        false,
                    ));
                    continue;
                };
                c.sample = Some(idx);
                c.semitones = number(oc, "pitch", 0.).clamp(-36., 36.);
                c.offset = number(oc, "offset", 0.).clamp(0., 8192.);
                c.fade_in = number(oc, "fadeIn", 0.).clamp(0., 8192.);
                c.fade_out = number(oc, "fadeOut", 0.).clamp(0., 8192.);
                c.gain_db = number(oc, "gainDb", 0.).clamp(-60., 12.);
                c.reverse = oc["reverse"] == true;
                c.repeat = oc["loop"] == true;
            } else {
                for n in items(&oc["notes"]) {
                    let Some(pitch) = n["pitch"].as_u64().filter(|n| *n < 128) else {
                        continue;
                    };
                    let start = number(n, "start", 0.);
                    if !(0.0..c.length).contains(&start) {
                        continue;
                    }
                    c.add(
                        pitch as u8,
                        start,
                        number(n, "duration", 0.25).clamp(0.001, MAX_BEATS),
                        number(n, "velocity", 0.8).clamp(0., 1.),
                    );
                }
            }
            t.clips.push(c);
        }
        p.tracks.push(t)
    }
    for section in items(&v["sections"]) {
        p.cues.push(Cue::new(
            number(section, "start", 0.),
            string(section, "name"),
            false,
        ));
    }
    for a in items(&v["annotations"]) {
        p.cues.push(Cue::new(
            number(a, "start", 0.),
            string(a, "text"),
            a["kind"] == "lyric",
        ));
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_future_song_keeps_extensions_and_audio() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("future.vibe");
        let mut song = Project::demo();
        add_sample(
            &mut song,
            "take",
            Sample::from_frames(vec![[0.1; 2]; 4800], 48000)?,
            0.,
        )?;
        let mut future = cloud_file(&song)?;
        future["version"] = 300.into();
        future["min_reader"] = 5.into();
        let metadata =
            serde_json::json!({"org.example.score":{"paper":"ivory","layers":[1,true,null]}});
        future["project"]["extensions"] = metadata.clone();
        let (mut p, old) = from_bytes(&serde_json::to_vec(&future)?)?;
        assert!(!old);
        p.name = "Edited".into();
        let image = SaveCache::default().prepare(&p)?;
        image.write(&path, || Ok(()))?;
        let data = fs::read(&path)?;
        use sha2::{Digest, Sha256};
        assert_eq!(image.digest(), format!("{:x}", Sha256::digest(&data)));
        let saved: Value = serde_json::from_slice(&data)?;
        assert_eq!(saved["project"]["extensions"], metadata);
        assert_eq!(saved["samples"], future["samples"]);
        assert_eq!(saved["project"]["name"], "Edited");
        assert_eq!(saved["version"], 5);
        assert_eq!(saved["min_reader"], 5);
        // Samples compare by address during editing. Compare the full wire data
        // after independent decodes, including the bytes and object IDs.
        let expected = cloud_file(&p)?;
        assert_eq!(cloud_file(&from_cloud(saved)?.0)?, expected);
        assert_eq!(cloud_file(&load(&path)?.0)?, expected);
        Ok(())
    }

    #[test]
    fn incompatible_files_fail_before_editing() -> Result<()> {
        let mut f = cloud_file(&Project::demo())?;
        f["version"] = 7.into();
        for floor in [Value::Null, 4.into(), 7.into()] {
            f["min_reader"] = floor;
            assert!(from_cloud(f.clone()).is_err());
            assert!(from_bytes(&serde_json::to_vec(&f)?).is_err());
        }
        f["min_reader"] = 6.into();
        f["project"]["tracks"][0]["future_fx"] = true.into();
        assert!(
            from_cloud(f.clone())
                .unwrap_err()
                .to_string()
                .contains("future_fx")
        );
        assert!(
            from_bytes(&serde_json::to_vec(&f)?)
                .unwrap_err()
                .to_string()
                .contains("future_fx")
        );
        Ok(())
    }

    #[test]
    fn expanded_limits_write_v6_and_ordinary_songs_stay_compatible() -> Result<()> {
        let mut song = Project::demo();
        assert!(header(&song)?.version < COMPATIBLE);
        // 49 tracks requires reader 6; dropping back to 48 restores older format.
        while song.tracks.len() < 49 {
            song.tracks.push(Track::new("Extra", Sound::Keys));
        }
        let doc = cloud_file(&song)?;
        assert_eq!(doc["version"], EXPANDED);
        assert_eq!(doc["min_reader"], EXPANDED);
        let (reloaded, _) = from_cloud(doc)?;
        assert_eq!(reloaded.tracks.len(), 49);
        song.tracks.truncate(48);
        assert!(header(&song)?.version < COMPATIBLE);
        // 9 inserts on one track requires reader 6.
        let slot: crate::plugins::Slot = serde_json::from_value(serde_json::json!({
            "uid": "a".repeat(32), "instrument": false, "bypass": false,
            "settings": [], "name": "EQ"
        }))?;
        for _ in 0..9 {
            song.tracks[0].inserts.push(slot.clone());
        }
        assert_eq!(header(&song)?.version, EXPANDED);
        song.tracks[0].inserts.truncate(8);
        assert!(header(&song)?.version < COMPATIBLE);
        Ok(())
    }

    #[test]
    fn newer_features_only_raise_the_floor_when_used() -> Result<()> {
        let mut song = Project::demo();
        let baseline = header(&song)?.version;
        assert!(baseline < COMPATIBLE);
        song.tracks[0].clips[0].notes[0].color = 2;
        let file = cloud_file(&song)?;
        assert_eq!(file["min_reader"], 5);
        let mut restored = from_cloud(file)?.0;
        restored.tracks[0].clips[0].notes[0].color = 0;
        assert_eq!(header(&restored)?.version, baseline);
        restored.tracks[0].routing.sends[7].1 = 0.4;
        assert_eq!(header(&restored)?.version, COMPATIBLE);
        Ok(())
    }

    #[test]
    fn recording_names_never_stop_an_older_vibe() -> Result<()> {
        let mut song = Project::demo();
        let frames = vec![[0.1; 2]; 4800];
        song.samples = vec![Sample::from_frames(frames, 48000)?];
        crate::edit::sampler(&mut song, 0, "Kit", &[(0, 60)])?;
        let zone = |p: &mut Project, name: &str| {
            p.tracks[0].sampler.as_mut().unwrap().zones[0].name = name.into();
        };
        zone(&mut song, "Kick 808");
        let file = cloud_file(&song)?;
        let saved = &file["project"]["tracks"][0]["sampler"]["zones"][0];
        assert!(saved.get("name").is_none(), "0.11.0 refuses it there");
        let (mut again, _) = from_cloud(file)?;
        let zones = &again.tracks[0].sampler.as_ref().unwrap().zones;
        assert_eq!(
            (zones[0].name.as_str(), &again.extensions),
            ("Kick 808", &None)
        );
        zone(&mut again, "");
        assert!(header(&again)?.version < COMPATIBLE);
        Ok(())
    }

    #[test]
    fn plugin_slide_settings_require_a_reader_that_keeps_them() -> Result<()> {
        let mut song = Project::demo();
        let slot = serde_json::from_value(serde_json::json!({
            "uid":"a".repeat(32), "instrument":true, "bypass":false,
            "settings":[], "name":"Keys"
        }))?;
        song.tracks[0].inserts.push(slot);
        assert!(header(&song)?.version < COMPATIBLE);
        song.tracks[0].inserts[0].bends = crate::plugins::Bends::Mpe;
        let file = cloud_file(&song)?;
        assert_eq!(file["min_reader"], COMPATIBLE);
        let (p, _) = from_cloud(file)?;
        assert_eq!(p.tracks[0].inserts[0].bends, crate::plugins::Bends::Mpe);
        Ok(())
    }

    #[test]
    fn desktop_document_bytes_are_stable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("song.vibe");
        let mut song = Project::default();
        for (version, numerator) in [(2, 4), (3, 3)] {
            song.meter = MeterMap::from_starts([(0., Signature::new(numerator, 4))])?;
            let expected = concat!(
                r#"{"format":"vibe-project","version":VERSION,"project":{"name":"Untitled","#,
                r#""bpm":100.0,"meter":[{"bar":1,"start":0.0,"numerator":BEATS,"denominator":4}],"#,
                r#""key":"C major","swing":0.0,"repeat":false,"loop_start":0.0,"loop_end":16.0,"#,
                r#""master_db":0.0,"tracks":[],"cues":[]},"samples":[]}"#,
            )
            .replace("VERSION", &version.to_string())
            .replace("BEATS", &numerator.to_string());

            save(&song, &path)?;
            assert_eq!(fs::read_to_string(&path)?, expected);
            let (loaded, imported) = load(&path)?;
            assert!(!imported);
            assert_eq!(from_cloud(cloud_file(&song)?)?, (loaded.clone(), false));
            save(&loaded, &path)?;
            assert_eq!(fs::read_to_string(&path)?, expected);
        }
        Ok(())
    }
}

#[test]
fn cached_saves_follow_sample_order_and_keep_original_json() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("audio.vibe");
    let mut p = Project::default();
    for level in [0.2, 0.7] {
        add_sample(
            &mut p,
            "take",
            Sample::from_frames(vec![[level; 2]; 4800], 48000)?,
            0.,
        )?;
    }
    let mut cache = SaveCache::default();
    for _ in 0..2 {
        cache.prepare(&p)?.write(&path, || Ok(()))?;
        let mut expected = header(&p)?;
        expected.samples = p
            .samples
            .iter()
            .map(|s| STANDARD.encode(&s.source))
            .collect();
        assert_eq!(fs::read(&path)?, serde_json::to_vec(&expected)?);
        p.samples.reverse();
    }
    Ok(())
}

#[test]
fn surround_folds_to_stereo_and_low_rates_say_what_works() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let write =
        |name: &str, channels: u16, rate: u32, frame: &[f32]| -> Result<std::path::PathBuf> {
            let path = dir.path().join(name);
            let spec = hound::WavSpec {
                channels,
                sample_rate: rate,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            };
            let mut w = hound::WavWriter::create(&path, spec)?;
            for _ in 0..4800 {
                for &x in frame {
                    w.write_sample(x)?;
                }
            }
            w.finalize()?;
            Ok(path)
        };
    // Left, right, centre, bass, back left and back right. Only the centre plays.
    let six = write("surround.wav", 6, 48_000, &[0., 0., 0.5, 0., 0., 0.])?;
    let mut p = Project::demo();
    let note = add_audio(&mut p, &six, 0.)?;
    assert_eq!(note.as_deref(), Some("Folded 6 channels to stereo"));
    let [l, r] = p.samples.last().unwrap().frames[2400];
    assert!(l > 0.05 && (l - r).abs() < 1e-6, "{l} {r}");
    let song = dir.path().join("song.vibe");
    save(&p, &song)?;
    assert_eq!(load(&song)?.0.samples.last().unwrap().frames[2400], [l, r]);
    let low = write("low.wav", 1, 4_000, &[0.1])?;
    let e = add_audio(&mut p, &low, 0.).unwrap_err();
    assert!(e.to_string().contains("8 to 192 kHz"), "{e}");
    Ok(())
}

#[test]
fn lossless_flac_preserves_stereo_channels_skips_32f_and_dedupes() -> Result<()> {
    let make_wav =
        |channels: u16, bits: u16, float: bool, frames: &[[f32; 2]]| -> Result<Vec<u8>> {
            let mut bytes = Vec::new();
            let spec = hound::WavSpec {
                channels,
                sample_rate: 48_000,
                bits_per_sample: bits,
                sample_format: if float {
                    hound::SampleFormat::Float
                } else {
                    hound::SampleFormat::Int
                },
            };
            let mut w = hound::WavWriter::new(Cursor::new(&mut bytes), spec)?;
            for &[l, r] in frames {
                let vals = [l, r];
                for &v in &vals[..usize::from(channels)] {
                    if float {
                        w.write_sample(v)?;
                    } else if bits == 24 {
                        w.write_sample((v * 8_388_607.).round() as i32)?;
                    } else {
                        w.write_sample((v * 32_767.).round() as i16)?;
                    }
                }
            }
            w.finalize()?;
            Ok(bytes)
        };
    let signal: Vec<[f32; 2]> = (0..12_000)
        .map(|i| {
            let s = (i as f32 * 0.04).sin() * 0.5;
            [s, s]
        })
        .collect();
    // Stereo WAV with identical L/R must stay stereo (2 channels in FLAC STREAMINFO),
    // never mono, while compressing much smaller and decoding bit-for-bit identically.
    let stereo_wav = Sample::decode(make_wav(2, 24, false, &signal)?, usize::MAX)?;
    assert!(stereo_wav.source.starts_with(b"RIFF"));
    let flac = stereo_wav.lossless_compress().expect("should compress");
    assert!(flac.source.starts_with(b"fLaC"));
    let stream_channels = ((flac.source[20] >> 1) & 0x07) + 1;
    assert_eq!(stream_channels, 2, "stereo recording must stay stereo");
    assert!(flac.source.len() < stereo_wav.source.len() / 2);
    assert_eq!(flac.frames.len(), stereo_wav.frames.len());
    assert!(
        flac.frames
            .iter()
            .zip(&stereo_wav.frames)
            .all(|(a, b)| a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits())
    );
    // Already-compressed FLAC is left alone.
    assert!(flac.lossless_compress().is_none());

    // 16-bit mono stays mono 16-bit FLAC.
    let mono_wav = Sample::decode(make_wav(1, 16, false, &signal)?, usize::MAX)?;
    let mono_flac = mono_wav.lossless_compress().expect("mono should compress");
    let mono_channels = ((mono_flac.source[20] >> 1) & 0x07) + 1;
    assert_eq!(mono_channels, 1);
    assert!(
        mono_flac
            .frames
            .iter()
            .zip(&mono_wav.frames)
            .all(|(a, b)| a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits())
    );

    // 32-bit float with precision beyond 24-bit integer PCM stays untouched as WAV.
    let float_frames: Vec<[f32; 2]> = (0..4096)
        .map(|i| {
            let v = (i as f32 * 0.01).sin() * 1e-5 + if i == 10 { 1.0 } else { 0. };
            [v, v * 0.5]
        })
        .collect();
    let wav32 = Sample::decode(make_wav(2, 32, true, &float_frames)?, usize::MAX)?;
    assert!(wav32.lossless_compress().is_none());

    // Merging duplicates + WAV->FLAC conversion produces zero History diff.
    let mut before = Project::default();
    let wav_a = stereo_wav.clone();
    let wav_b = Sample::decode(make_wav(2, 24, false, &signal)?, usize::MAX)?;
    before.samples = vec![wav_a, wav_b];
    for i in 0..2 {
        let mut t = Track::new(&format!("T{i}"), Sound::Audio);
        let mut c = Clip::new("C", 0., 1.);
        c.sample = Some(i);
        t.clips.push(c);
        before.tracks.push(t);
    }
    let mut after = before.clone();
    assert!(optimize_samples(&mut after));
    assert_eq!(after.samples.len(), 1);
    assert!(after.samples[0].source.starts_with(b"fLaC"));
    assert_eq!(after.tracks[0].clips[0].sample, Some(0));
    assert_eq!(after.tracks[1].clips[0].sample, Some(0));
    assert!(crate::versions::diff(&before, &after).is_empty());

    // First converted save reloads cleanly and removes temporary backup.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("legacy.vibe");
    save(&before, &path)?;
    let before_size = fs::metadata(&path)?.len();
    let image = SaveCache::default().prepare(&after)?;
    save_with_backup(&image, &after, &path, Some(dir.path()), || Ok(()))?;
    let after_size = fs::metadata(&path)?.len();
    assert!(after_size < before_size / 2);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    let (reloaded, _) = load(&path)?;
    assert_eq!(reloaded.samples.len(), 1);
    assert!(reloaded.samples[0].same_audio(&before.samples[0]));
    Ok(())
}
