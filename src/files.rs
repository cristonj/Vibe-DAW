//! The .vibe envelope uses the same JSON fields on disk and in the cloud.
//! Version 1 imports web songs as copies. Version 2 is the desktop baseline.
//! Version 3 protects meter changes, inserts and automation from older readers
//! that would silently drop them. Write version 2 whenever those features are absent.
//! Version 4 likewise protects stretching, channel effects, instruments, tempo
//! maps, takes and timed lyrics.
//! Missing and duplicate IDs are repaired from the original file bytes on disk
//! or the serialized JSON value in the cloud. Keep these inputs distinct.
pub(crate) mod exchange;
use crate::model::*;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{Cursor, Write},
    path::Path,
    sync::Arc,
};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions,
    io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

pub(crate) const MAX_FILE: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_FRAMES: usize = 48_000 * 60 * 10;
/// Decoded stereo frames and the original encoded bytes used when saving.
#[derive(Debug)]
pub struct Sample {
    pub rate: u32,
    pub frames: Vec<[f32; 2]>,
    pub(crate) source: Arc<[u8]>,
    source_hash: std::sync::OnceLock<String>,
    peaks: Vec<f32>,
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
    pub(crate) fn encoded_len(&self) -> usize {
        self.source.len()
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
    pub fn seconds(&self) -> f32 {
        self.frames.len() as f32 / self.rate as f32
    }
    /// A new project recording from processed audio, stored as 24-bit WAV.
    /// Levels above full scale are clamped, so trim first.
    #[allow(dead_code)]
    pub(crate) fn from_frames(frames: Vec<[f32; 2]>, rate: u32) -> Result<Arc<Self>> {
        ensure!(!frames.is_empty(), "No audio frames");
        let mut wav = Cursor::new(Vec::with_capacity(frames.len() * 6 + 128));
        let mut writer = hound::WavWriter::new(
            &mut wav,
            hound::WavSpec {
                channels: 2,
                sample_rate: rate,
                bits_per_sample: 24,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        for value in frames.iter().flatten() {
            writer.write_sample((value.clamp(-1., 1.) * 8_388_607.).round() as i32)?;
        }
        writer.finalize()?;
        Self::decode(wav.into_inner(), frames.len())
    }
    /// Audio for playback only. It has no encoded source and cannot be saved.
    #[allow(dead_code)]
    pub(crate) fn transient(frames: Vec<[f32; 2]>, rate: u32) -> Arc<Self> {
        Arc::new(Self {
            peaks: frames.chunks(64).map(max_abs).collect(),
            source: Arc::new([]),
            source_hash: Default::default(),
            rate,
            frames,
        })
    }
    /// Playback-only excerpt. No waveform peaks or encoded source are needed.
    pub(crate) fn sparse(frames: Vec<[f32; 2]>, rate: u32) -> Arc<Self> {
        Arc::new(Self {
            peaks: vec![],
            source: Arc::new([]),
            source_hash: Default::default(),
            rate,
            frames,
        })
    }
    pub(crate) fn decode(data: Vec<u8>, limit: usize) -> Result<Arc<Self>> {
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
        let track = format.default_track().context("Missing audio track")?;
        let id = track.id;
        let mut decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())?;
        let mut frames = Vec::new();
        let mut rate = 0;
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
            let channels = spec.channels.count();
            ensure!(
                (1..=2).contains(&channels) && (8000..=192000).contains(&rate),
                "Use mono or stereo audio at 8–192 kHz"
            );
            ensure!(
                frames.len() + audio.frames() <= limit,
                "Project audio limit reached (10 minutes at 48 kHz)"
            );
            let mut buf = SampleBuffer::<f32>::new(audio.frames() as u64, spec);
            buf.copy_interleaved_ref(audio);
            for f in buf.samples().chunks_exact(channels) {
                ensure!(f.iter().all(|x| x.is_finite()), "Non-finite audio");
                frames.push([f[0].clamp(-4., 4.), f[channels - 1].clamp(-4., 4.)]);
            }
        }
        ensure!(!frames.is_empty(), "No audio frames");
        Ok(Arc::new(Self {
            peaks: frames.chunks(64).map(max_abs).collect(),
            source,
            source_hash: Default::default(),
            rate,
            frames,
        }))
    }
}
pub fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    ensure!(fs::metadata(path)?.len() <= limit, "File is too large");
    Ok(fs::read(path)?)
}
pub fn atomic(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    write(tmp.as_file_mut())?;
    tmp.as_file_mut().flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
pub fn add_audio(p: &mut Project, path: &Path, start: f32) -> Result<()> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let bytes = read_limited(path, MAX_FILE / 2)?;
    let sample = Sample::decode(
        bytes,
        MAX_FRAMES.saturating_sub(p.samples.iter().map(|s| s.frames.len()).sum()),
    )?;
    add_sample(p, &name, sample, start)
}
pub(crate) fn add_sample(
    p: &mut Project,
    name: &str,
    sample: Arc<Sample>,
    start: f32,
) -> Result<()> {
    ensure!(
        p.samples.iter().map(|s| s.frames.len()).sum::<usize>() + sample.frames.len() <= MAX_FRAMES,
        "Project audio limit reached"
    );
    let mut t = Track::new(name, Sound::Audio);
    let clock = p.clock();
    let mut clip = Clip::new(
        name,
        start,
        (clock.beat(clock.seconds(start as f64) + sample.seconds() as f64) as f32 - start)
            .max(0.01),
    );
    clip.sample = Some(p.samples.len());
    t.clips.push(clip);
    p.samples.push(sample);
    p.tracks.push(t);
    if let Err(e) = p.validate() {
        p.tracks.pop();
        p.samples.pop();
        return Err(e);
    }
    Ok(())
}
const FORMAT: &str = "vibe-project";
const WEB: u8 = 1;
const DESKTOP: u8 = 2;
const EXTENDED: u8 = 3;
const MODERN: u8 = 4;

#[derive(Serialize, Deserialize)]
struct Document {
    format: String,
    version: u8,
    project: Project,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    insert_ids: Vec<Vec<crate::model::ObjectId>>,
    samples: Vec<String>,
}
fn header(p: &Project) -> Result<Document> {
    p.validate()?;
    Ok(Document {
        format: FORMAT.into(),
        version: if p.modern() {
            MODERN
        } else if p.meter != MeterMap::default()
            || p.tracks
                .iter()
                .any(|t| !t.inserts.is_empty() || !t.automation.is_empty())
        {
            EXTENDED
        } else {
            DESKTOP
        },
        insert_ids: if p.tracks.iter().any(|t| !t.inserts.is_empty()) {
            p.tracks
                .iter()
                .map(|t| t.inserts.iter().map(|s| s.id).collect())
                .collect()
        } else {
            vec![]
        },
        project: p.clone(),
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
    samples: Vec<Arc<String>>,
}
impl SaveCache {
    pub(crate) fn prepare(&mut self, p: &Project) -> Result<SaveImage> {
        let mut prefix = serde_json::to_vec(&header(p)?)?;
        // "samples" is the last field. Standard base64 never needs JSON escaping.
        ensure!(
            prefix.ends_with(br#""samples":[]}"#),
            "Invalid project header"
        );
        prefix.truncate(prefix.len() - 2);
        self.entries.retain(|_, (key, _)| key.strong_count() != 0);
        let mut bytes = self.entries.values().map(|(_, s)| s.len()).sum::<usize>();
        let mut samples = Vec::with_capacity(p.samples.len());
        let mut size = prefix.len() + 2;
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
        Ok(SaveImage { prefix, samples })
    }
}
impl SaveImage {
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
            writer.write_all(b"]}")?;
            writer.flush()?;
            check()
        })
    }
}
pub fn load(path: &Path) -> Result<(Project, bool)> {
    let data = read_limited(path, MAX_FILE)?;
    #[derive(Deserialize)]
    struct Header {
        format: String,
        version: u8,
    }
    let h: Header = serde_json::from_slice(&data)?;
    ensure!(h.format == FORMAT, "Not a Vibe project");
    restore(
        Some(h.version),
        &data,
        &mut serde_json::Deserializer::from_slice(&data),
    )
}

pub fn from_cloud(value: Value) -> Result<(Project, bool)> {
    ensure!(value["format"] == FORMAT, "Not a Vibe project");
    let data = serde_json::to_vec(&value)?;
    let version = value["version"].as_u64().and_then(|v| u8::try_from(v).ok());
    restore(version, &data, value)
}

fn restore<'de>(
    version: Option<u8>,
    bytes: &[u8],
    input: impl serde::Deserializer<'de, Error = serde_json::Error>,
) -> Result<(Project, bool)> {
    let imported = version == Some(WEB);
    let mut project = match version {
        Some(WEB) => legacy(Value::deserialize(input)?)?,
        Some(DESKTOP | EXTENDED | MODERN) => restore_document(Document::deserialize(input)?)?,
        _ => bail!("Unsupported Vibe file version"),
    };
    project.validate()?;
    compact(&mut project);
    project.identify(bytes, imported);
    Ok((project, imported))
}

fn restore_document(d: Document) -> Result<Project> {
    let mut p = d.project;
    for (t, ids) in p.tracks.iter_mut().zip(d.insert_ids) {
        for (s, id) in t.inserts.iter_mut().zip(ids) {
            s.id = id
        }
    }
    let mut left = MAX_FRAMES;
    for encoded in d.samples {
        let s = Sample::decode(STANDARD.decode(encoded)?, left)?;
        left -= s.frames.len();
        p.samples.push(s);
    }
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
                        format!("Missing web audio · {} / {}", t.name, c.name),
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
