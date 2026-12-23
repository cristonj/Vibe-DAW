//! Immutable, request-scoped snapshots. No path is exposed to the model.
use crate::{dsp, files::Sample};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{io::Cursor, path::Path, sync::Arc};

pub const LIMIT: usize = 24 * 1024 * 1024;
pub const COUNT: usize = 8;

#[derive(Clone)]
pub struct File {
    pub name: String,
    pub bytes: Arc<[u8]>,
    pub kind: Kind,
    // Full source stays local. Provider adapters see only the bounded excerpt.
    original: Option<Arc<[u8]>>,
}
#[derive(Clone)]
pub enum Kind {
    Image(&'static str),
    Audio(Value),
    Text,
    Binary,
}

pub fn mono_wav(frames: &[[f32; 2]], rate: u32, output: u32) -> Result<Vec<u8>> {
    let mono: Vec<_> = frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    let mut wav = Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: output,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(&mut wav, spec)?;
    for v in dsp::signal::resample(&mono, rate as f64 / output as f64) {
        writer.write_sample((v.clamp(-1., 1.) * 32767.) as i16)?;
    }
    writer.finalize()?;
    Ok(wav.into_inner())
}

impl File {
    pub fn read(path: &Path, room: usize) -> Result<Self> {
        let name = path
            .file_name()
            .context("Choose a file")?
            .to_string_lossy()
            .into_owned();
        ensure!(path.is_file(), "Choose a regular file");
        let bytes = crate::files::read_limited(path, room as u64)?;
        Self::new(name, bytes)
    }
    pub fn new(name: String, bytes: Vec<u8>) -> Result<Self> {
        ensure!(
            !bytes.is_empty() && bytes.len() <= LIMIT,
            "Choose a nonempty file up to 24 MiB"
        );
        let ext = Path::new(&name)
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let kind = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png) => Kind::Image("image/png"),
            Ok(image::ImageFormat::Jpeg) => Kind::Image("image/jpeg"),
            Ok(image::ImageFormat::WebP) => Kind::Image("image/webp"),
            Ok(image::ImageFormat::Gif) => Kind::Image("image/gif"),
            _ if matches!(
                ext.as_str(),
                "wav"
                    | "flac"
                    | "ogg"
                    | "mp3"
                    | "m4a"
                    | "mp4"
                    | "m4v"
                    | "mov"
                    | "aac"
                    | "aiff"
                    | "aif"
            ) =>
            {
                let original = Arc::from(bytes.as_slice());
                let sample = Sample::decode(bytes, crate::files::MAX_FRAMES)
                    .context("Could not decode attached audio")?;
                let rate = sample.rate;
                let excerpt = &sample.frames[..sample.frames.len().min(rate as usize * 30)];
                let analysis = json!({"seconds":sample.frames.len() as f32 / rate as f32, "sample_rate":rate,
                    "analyzed_seconds":excerpt.len() as f32 / rate as f32,
                    "estimated_tempo":dsp::analysis::tempo(excerpt,rate,None),
                    "estimated_key":dsp::analysis::key(excerpt,rate)});
                return Ok(Self {
                    name,
                    bytes: mono_wav(excerpt, rate, 24000)?.into(),
                    kind: Kind::Audio(analysis),
                    original: Some(original),
                });
            }
            _ if !bytes.contains(&0) && std::str::from_utf8(&bytes).is_ok() => Kind::Text,
            _ => Kind::Binary,
        };
        Ok(Self {
            name,
            kind,
            original: None,
            bytes: bytes.into(),
        })
    }
    pub fn size(&self) -> usize {
        self.original.as_ref().map_or(self.bytes.len(), |source| {
            source.len().max(self.bytes.len())
        })
    }
    pub(super) fn recording(&self, limit: usize) -> Result<Arc<Sample>> {
        let bytes = self
            .original
            .as_ref()
            .context("This attachment has no audio")?;
        Sample::decode(bytes.to_vec(), limit)
    }
    pub fn description(&self, hears: bool) -> &'static str {
        match self.kind {
            Kind::Text => "Text",
            Kind::Image(_) => "Image",
            Kind::Audio(_) if hears => "Analysis + up to 30s audio",
            Kind::Audio(_) => "Analysis only",
            Kind::Binary => "Binary · readable in chunks",
        }
    }
    pub fn describe(&self, id: usize, hears: bool) -> Value {
        let mut info = json!({"id":id,"name":self.name,"format":self.description(hears)});
        match &self.kind {
            Kind::Text => {
                let text = std::str::from_utf8(&self.bytes).expect("checked on load");
                info["text"] = json!(&text[..text.floor_char_boundary(text.len().min(12000))]);
                info["total_bytes"] = json!(text.len());
            }
            Kind::Audio(metrics) => {
                info["analysis"] = metrics.clone();
                info["source"] = json!(format!("attachment-{id}"));
            }
            Kind::Binary => info["total_bytes"] = json!(self.bytes.len()),
            Kind::Image(mime) => info["mime"] = json!(mime),
        }
        info
    }
    pub fn chunk(&self, offset: usize) -> Result<Value> {
        ensure!(offset < self.bytes.len(), "Offset outside attached file");
        let end = (offset + 12000).min(self.bytes.len());
        match self.kind {
            Kind::Text => {
                let text = std::str::from_utf8(&self.bytes)?;
                let end = text.floor_char_boundary(end);
                Ok(json!({"text":&text[text.floor_char_boundary(offset)..end],"end":end}))
            }
            Kind::Binary => {
                Ok(json!({"base64":STANDARD.encode(&self.bytes[offset..end]),"end":end}))
            }
            _ => anyhow::bail!("Use the supplied media or analysis"),
        }
    }
}

#[test]
fn scoped_reads_preserve_unicode_and_bound_binary() -> Result<()> {
    let f = File::new("lyrics.txt".into(), "🎵".repeat(3100).into_bytes())?;
    assert_eq!(f.chunk(12001)?["text"], "🎵".repeat(100));
    assert!(f.chunk(usize::MAX).is_err());
    let f = File::new("riff.bin".into(), vec![0, 1, 255])?;
    assert_eq!(f.chunk(0)?["base64"], "AAH/");
    Ok(())
}
