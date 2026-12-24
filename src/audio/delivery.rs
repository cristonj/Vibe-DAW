//! Native WAV, FLAC and AIFF rendering. Optional lossy formats use the
//! musician's installed FFmpeg.
use super::*;
use crate::work::{Part, Progress};
use std::{
    io::{BufWriter, Read},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Format {
    Wav,
    Flac,
    Aiff,
    Mp3,
    Aac,
    Opus,
    Vorbis,
}
impl Format {
    pub const ALL: [Self; 7] = [
        Self::Wav,
        Self::Flac,
        Self::Aiff,
        Self::Mp3,
        Self::Aac,
        Self::Opus,
        Self::Vorbis,
    ];
    pub fn ext(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Aiff => "aiff",
            Self::Mp3 => "mp3",
            Self::Aac => "m4a",
            Self::Opus => "opus",
            Self::Vorbis => "ogg",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::Aiff => "AIFF",
            Self::Mp3 => "MP3",
            Self::Aac => "AAC",
            Self::Opus => "Opus",
            Self::Vorbis => "Vorbis",
        }
    }
    pub fn lossy(self) -> bool {
        !matches!(self, Self::Wav | Self::Flac | Self::Aiff)
    }
    pub fn needs_ffmpeg(self) -> bool {
        self.lossy()
    }
    pub fn rates(self) -> &'static [u32] {
        match self {
            Self::Opus => &[48000],
            Self::Mp3 | Self::Vorbis | Self::Aac => &[44100, 48000],
            _ => &[44100, 48000, 88200, 96000],
        }
    }
}

/// Finds FFmpeg on PATH or in standard desktop install folders (such as
/// Homebrew on macOS when launched from Finder).
pub(crate) fn ffmpeg() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain(crate::providers::desktop_bins())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            {
                path.is_file()
            }
        })
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Mix {
    pub format: Format,
    pub rate: u32,
    pub mono: bool,
    pub bits: u16,
    pub kbps: u16,
    pub ring: bool,
    pub target: Option<f32>,
    pub artist: String,
    #[serde(skip)]
    pub title: String,
    #[serde(skip)]
    pub cover: Option<PathBuf>,
    #[serde(skip)]
    pub range: Option<(f32, f32)>,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            format: Format::Wav,
            rate: EXPORT_RATE,
            mono: false,
            bits: 24,
            kbps: 192,
            ring: false,
            target: None,
            artist: String::new(),
            title: String::new(),
            cover: None,
            range: None,
        }
    }
}

type Sink<'a> = dyn FnMut(Frame) -> Result<()> + 'a;

impl Mix {
    fn render(&self, p: &Project, progress: Part, write: &mut Sink<'_>) -> Result<()> {
        let mut engine = Renderer::new(p, self.rate, false);
        engine.check_plugins()?;
        if let Some((start, end)) = self.range {
            ensure!(
                start >= 0. && end > start && end.is_finite(),
                "Choose a range to export"
            );
            let cut = (engine.clock.seconds(end.into()) * engine.rate).round() as u64;
            engine.end = cut;
            if self.ring {
                // Stop the score before look-ahead, leaving the effect returns running.
                for (_, track) in &mut engine.tracks {
                    track.events.retain(|e| e.start < cut);
                    for e in &mut track.events {
                        e.end = e.end.min(cut);
                    }
                }
                engine.end += live::tail(p, self.rate);
            }
            engine.seek(start);
        }
        ensure!(engine.position < engine.end, "Choose a longer range");
        let frames = engine.end - engine.position;
        for n in 0..frames {
            if n.is_multiple_of(4096) {
                progress.step(n as f64 / frames as f64)?;
            }
            let [l, r] = engine.next_offline().context("Render ended early")?;
            write(if self.mono {
                [(l + r) * 0.5, 0.]
            } else {
                [l, r]
            })?;
        }
        engine.check_plugins()?;
        progress.step(1.)
    }

    fn channels(&self) -> u16 {
        if self.mono { 1 } else { 2 }
    }
    fn wav(
        &self,
        file: &mut std::fs::File,
        bits: u16,
        feed: impl FnOnce(&mut Sink<'_>) -> Result<()>,
    ) -> Result<()> {
        let mut w = hound::WavWriter::new(
            BufWriter::new(file),
            hound::WavSpec {
                channels: self.channels(),
                sample_rate: self.rate,
                bits_per_sample: bits,
                sample_format: if bits == 32 {
                    hound::SampleFormat::Float
                } else {
                    hound::SampleFormat::Int
                },
            },
        )?;
        feed(&mut |frame| {
            for &v in &frame[..self.channels() as usize] {
                match bits {
                    32 => w.write_sample(v)?,
                    24 => w.write_sample((v.clamp(-1., 1.) * 8388607.).round() as i32)?,
                    _ => w.write_sample((v.clamp(-1., 1.) * 32767.).round() as i16)?,
                }
            }
            Ok(())
        })?;
        w.finalize()?;
        Ok(())
    }
    /// Roughly how large the file will be. Compressed formats depend on the music:
    /// FLAC shares and the encoders' drift from the asked bitrate are measured averages.
    pub fn bytes(&self, p: &Project) -> u64 {
        let rate = f64::from(self.rate);
        let (start, end) = self.range.unwrap_or((0., p.beats()));
        let mut seconds = p.clock().span(start.into(), end.into());
        if self.range.is_none() || self.ring {
            seconds += live::tail(p, self.rate) as f64 / rate;
        }
        let channels = if self.mono { 1. } else { 2. };
        let pcm = rate * channels * f64::from(self.bits) / 8.;
        let coded = f64::from(self.kbps) * 125.;
        let per_second = match self.format {
            Format::Wav | Format::Aiff => pcm,
            Format::Flac if self.bits == 16 => pcm * 0.45,
            Format::Flac => pcm * 0.62,
            Format::Opus => coded * 1.12,
            Format::Vorbis => coded * 0.85,
            Format::Mp3 | Format::Aac => coded,
        };
        (seconds * per_second) as u64
    }
    fn measure(
        &self,
        p: &Project,
        source: &Path,
        progress: &Progress,
        message: &mut String,
    ) -> Result<f32> {
        let mut gain = 1.;
        let mut meter = self.target.map(|_| crate::dsp::live::Meter::new(self.rate));
        let mut block = Vec::with_capacity(4096);
        self.wav(&mut std::fs::File::create(source)?, 32, |write| {
            self.render(p, progress.part(0., 0.85), &mut |frame| {
                if let Some(m) = &mut meter {
                    block.push(frame);
                    if block.len() == 4096 {
                        m.hear(&block);
                        block.clear();
                    }
                }
                write(frame)
            })
        })?;
        if let (Some(target), Some(mut meter)) = (self.target, meter) {
            meter.hear(&block);
            let levels = meter.finish();
            // Leave room for rounding and dither at the highest sample.
            let ceiling = -1.002 - levels.true_peak.unwrap_or(-120.);
            let wanted = levels.integrated.map_or(0., |v| target - v);
            let change = wanted.min(ceiling);
            gain = 10f32.powf(change / 20.);
            if let Some(level) = levels.integrated {
                *message += &format!(" · {:.1} LUFS", level + change);
                if change < wanted {
                    *message += &format!(". Peaks held it back from {target}.");
                }
            } else {
                *message += " · Too quiet to measure loudness";
            }
        }
        Ok(gain)
    }

    pub fn export(&self, p: &Project, path: &Path, progress: &Progress) -> Result<String> {
        ensure!(
            self.format.rates().contains(&self.rate),
            "Unsupported sample rate"
        );
        let mut message = format!(
            "Exported {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        if self.target.is_none() && !self.format.lossy() {
            self.native(p, path, progress, None)?;
            return Ok(message);
        }
        let encoder = if self.format.lossy() {
            Some(ffmpeg().context(
                "Install FFmpeg to export MP3, AAC, Opus or Vorbis, or choose WAV, FLAC or AIFF.",
            )?)
        } else {
            None
        };
        let folder = tempfile::tempdir_in(path.parent().unwrap_or(Path::new(".")))?;
        let source = folder.path().join("render.wav");
        let gain = self.measure(p, &source, progress, &mut message)?;
        if let Some(exe) = encoder {
            self.encode(&exe, &source, path, gain, progress)?;
            progress.set(1.);
        } else {
            self.native(p, path, progress, Some((&source, gain)))?;
        }
        Ok(message)
    }

    fn native(
        &self,
        p: &Project,
        path: &Path,
        progress: &Progress,
        measured: Option<(&Path, f32)>,
    ) -> Result<()> {
        use Format::*;
        let gain = measured.map_or(1., |(_, gain)| gain);
        let feed = |write: &mut Sink<'_>| {
            // Two independent uniform draws give triangular noise within one 16-bit step.
            let mut seed = 0x1b87_359du32;
            let mut random = || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 8) as f32 / 16777216.
            };
            let mut send = |mut frame: Frame| {
                for v in &mut frame[..self.channels() as usize] {
                    *v *= gain;
                    if self.bits == 16 {
                        *v += (random() - random()) / 32767.;
                    }
                }
                if self.mono {
                    frame[1] = frame[0];
                }
                write(frame)
            };
            if let Some((source, _)) = measured {
                let mut reader = hound::WavReader::open(source)?;
                let count = reader.duration();
                let mut samples = reader.samples::<f32>();
                let part = progress.part(0.85, 1.);
                for i in 0..count {
                    if i.is_multiple_of(4096) {
                        part.step(i as f64 / count as f64)?;
                    }
                    let mut frame = [0.; 2];
                    for v in &mut frame[..self.channels() as usize] {
                        *v = samples.next().context("Incomplete render")??;
                    }
                    send(frame)?;
                }
                part.step(1.)
            } else {
                self.render(p, progress.whole(), &mut send)
            }
        };
        files::atomic(path, |file| {
            let channels = self.channels();
            match self.format {
                Wav => self.wav(file, self.bits, feed)?,
                Flac => {
                    let mut w = files::flac::Writer::new(
                        BufWriter::new(file),
                        self.rate,
                        channels,
                        self.bits,
                    )?;
                    w.tags(&self.title, &self.artist, self.cover.as_deref())?;
                    feed(&mut |frame| w.write_frame(frame))?;
                    w.finalize()?;
                }
                Aiff => {
                    let mut w = files::aiff::Writer::new(
                        BufWriter::new(file),
                        self.rate,
                        channels,
                        self.bits,
                    )?;
                    feed(&mut |frame| w.write_frame(frame))?;
                    w.finalize()?;
                }
                _ => unreachable!(),
            }
            Ok(())
        })
    }
    fn encode(
        &self,
        exe: &Path,
        source: &Path,
        path: &Path,
        gain: f32,
        progress: &Progress,
    ) -> Result<()> {
        use Format::*;
        let dest = source.with_file_name(format!("mix.{}", self.format.ext()));
        let mut cmd = Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let codec = match self.format {
            Mp3 => "libmp3lame",
            Opus => "libopus",
            Vorbis => "libvorbis",
            Aac => "aac",
            Wav | Flac | Aiff => unreachable!(),
        };
        cmd.args(["-nostdin", "-v", "error", "-i"]).arg(source);
        if matches!(self.format, Mp3 | Aac)
            && let Some(cover) = &self.cover
        {
            let (mime, data) = files::read_cover(cover)?;
            let image = source.with_file_name(if mime == "image/png" {
                "cover.png"
            } else {
                "cover.jpg"
            });
            std::fs::write(&image, data)?;
            cmd.args(["-i"]).arg(image).args([
                "-map",
                "0:a",
                "-map",
                "1:v:0",
                "-c:v",
                "copy",
                "-disposition:v:0",
                "attached_pic",
            ]);
        }
        if gain != 1. {
            cmd.args(["-af", &format!("volume={gain}")]);
        }
        for (key, value) in [("title", &self.title), ("artist", &self.artist)] {
            if !value.is_empty() {
                cmd.args(["-metadata", &format!("{key}={value}")]);
            }
        }
        cmd.args(["-c:a", codec, "-b:a", &format!("{}k", self.kbps)]);
        let mut child = cmd
            .arg(&dest)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stderr = child.stderr.take().context("FFmpeg has no messages")?;
        let messages = std::thread::spawn(move || {
            let mut bytes = vec![];
            let _ = stderr.read_to_end(&mut bytes);
            bytes
        });
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if progress.stopped() {
                let _ = child.kill();
                let _ = child.wait();
            }
            progress.check()?;
            std::thread::sleep(Duration::from_millis(30));
        };
        let messages = messages.join().unwrap_or_default();
        ensure!(
            status.success(),
            "FFmpeg could not encode {}. {}",
            self.format.label(),
            String::from_utf8_lossy(&messages)
                .chars()
                .take(400)
                .collect::<String>()
        );
        files::atomic(path, |f| {
            let mut encoded = std::fs::File::open(dest)?;
            ensure!(std::io::copy(&mut encoded, f)? > 0, "No encoded audio");
            Ok(())
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn test_song() -> Project {
        let mut p = Project {
            bpm: 120.,
            ..Default::default()
        };
        let mut t = Track::new("Keys", Sound::Keys);
        let mut c = Clip::new("Lead", 0., 4.);
        c.add(60, 1., 1., 0.8);
        t.clips.push(c);
        p.tracks.push(t);
        p
    }

    #[test]
    fn ranged_export_keeps_only_the_effect_return_after_the_cut() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("range.wav");
        let mut p = test_song();
        p.tracks[0].space = 0.7;
        let mut mix = Mix {
            range: Some((1., 2.)),
            bits: 32,
            ..Default::default()
        };
        let read = |mix: &Mix, p: &Project| -> Result<Vec<f32>> {
            mix.export(p, &path, &Progress::default())?;
            Ok(hound::WavReader::open(&path)?
                .samples::<f32>()
                .collect::<hound::Result<_>>()?)
        };
        let cut = read(&mix, &p)?;
        assert_eq!(cut.len(), 48000);
        assert_eq!(mix.bytes(&p), 192000);
        mix.ring = true;
        let tail = read(&mix, &p)?;
        assert_eq!(tail.len(), 240000);
        assert_eq!(mix.bytes(&p), 960000);
        assert_eq!(cut, tail[..cut.len()]);
        assert!(tail[cut.len()..].iter().any(|v| v.abs() > 1e-5));
        p.tracks[0].clips[0].add(76, 2., 1., 1.);
        assert_eq!(tail, read(&mix, &p)?);
        Ok(())
    }

    #[test]
    fn dither_is_repeatable_and_below_two_steps_on_silence() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("silence.wav");
        let mix = Mix {
            bits: 16,
            range: Some((0., 0.5)),
            ..Default::default()
        };
        let render = || -> Result<Vec<u8>> {
            mix.export(&Project::default(), &path, &Progress::default())?;
            Ok(std::fs::read(&path)?)
        };
        assert_eq!(render()?, render()?);
        let samples = hound::WavReader::open(path)?
            .samples::<i16>()
            .collect::<hound::Result<Vec<_>>>()?;
        assert!(samples.iter().all(|v| v.abs() < 2));
        assert!(samples.contains(&1) && samples.contains(&-1));
        Ok(())
    }

    #[test]
    fn loudness_hits_the_target_or_reports_the_peak_ceiling() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("level.wav");
        for target in [-24., -1.] {
            let mix = Mix {
                target: Some(target),
                range: Some((1., 2.)),
                ..Default::default()
            };
            let message = mix.export(&test_song(), &path, &Progress::default())?;
            let audio = Sample::decode(std::fs::read(&path)?, usize::MAX)?;
            let levels = crate::dsp::analysis::levels(&audio.frames, mix.rate);
            let peak = levels.true_peak_dbfs.unwrap();
            assert!(peak <= -1., "{peak}");
            if target == -24. {
                assert!((levels.lufs.unwrap() - target).abs() < 0.1, "{message}");
                assert!(!message.contains("Peaks"));
            } else {
                assert!(peak > -1.01);
                assert!(message.contains("Peaks held it back from -1."));
            }
        }
        Ok(())
    }

    fn tagged(folder: &Path) -> Result<Mix> {
        let cover = folder.join("cover.png");
        image::RgbImage::new(8, 8).save(&cover)?;
        Ok(Mix {
            format: Format::Flac,
            title: "A title".into(),
            artist: "An artist".into(),
            cover: Some(cover),
            range: Some((1., 2.)),
            ..Default::default()
        })
    }

    #[test]
    fn native_flac_tags_and_cover_read_back() -> Result<()> {
        use symphonia::core::{io::MediaSourceStream, probe::Hint};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tagged.flac");
        let mix = tagged(dir.path())?;
        mix.export(&test_song(), &path, &Progress::default())?;
        let stream =
            MediaSourceStream::new(Box::new(std::fs::File::open(path)?), Default::default());
        let mut format = symphonia::default::get_probe()
            .format(
                &Hint::new(),
                stream,
                &Default::default(),
                &Default::default(),
            )?
            .format;
        let metadata = format.metadata();
        let revision = metadata.current().unwrap();
        for (key, value) in [("TITLE", mix.title), ("ARTIST", mix.artist)] {
            assert!(
                revision
                    .tags()
                    .iter()
                    .any(|tag| tag.key.eq_ignore_ascii_case(key) && tag.value.to_string() == value)
            );
        }
        assert_eq!(
            revision.visuals()[0].data.as_ref(),
            std::fs::read(mix.cover.unwrap())?
        );
        Ok(())
    }

    #[test]
    fn installed_ffmpeg_writes_tags_and_supported_covers() -> Result<()> {
        if ffmpeg().is_none() || Command::new("ffprobe").arg("-version").output().is_err() {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let mut mix = tagged(dir.path())?;
        mix.target = Some(-20.);
        for format in [Format::Mp3, Format::Aac, Format::Opus, Format::Vorbis] {
            mix.format = format;
            let path = dir.path().join(format!("song.{}", format.ext()));
            mix.export(&test_song(), &path, &Progress::default())?;
            let probe = Command::new("ffprobe")
                .args(["-v", "error", "-show_streams", "-show_format"])
                .arg(path)
                .output()?;
            let info = String::from_utf8(probe.stdout)?;
            assert!(
                info.contains("A title") && info.contains("An artist"),
                "{format:?} {info}"
            );
            assert_eq!(
                info.contains("attached_pic=1"),
                matches!(format, Format::Mp3 | Format::Aac),
                "{format:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn the_estimate_is_close_to_the_file_it_writes() {
        let folder = tempfile::tempdir().unwrap();
        let p = Project::default();
        for (mono, bits, rate) in [(false, 24, 48000), (true, 16, 44100)] {
            let mix = Mix {
                mono,
                bits,
                rate,
                ..Default::default()
            };
            let path = folder.path().join(format!("{bits}.wav"));
            mix.export(&p, &path, &Progress::default()).unwrap();
            let real = std::fs::metadata(path).unwrap().len() as f64;
            assert!((mix.bytes(&p) as f64 / real - 1.).abs() < 0.03);
        }
    }

    #[test]
    fn native_flac_and_aiff_match_wav_without_ffmpeg() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut p = Project::default();
        let mut t = Track::new("Keys", Sound::Keys);
        let mut c = Clip::new("Lead", 0., 2.);
        c.add(60, 0., 1., 0.8);
        t.clips.push(c);
        p.tracks.push(t);
        for (mono, bits, rate) in [
            (false, 24, 48_000),
            (false, 16, 44_100),
            (true, 24, 88_200),
            (true, 16, 96_000),
        ] {
            let wav_path = folder.path().join(format!("ref-{mono}-{bits}-{rate}.wav"));
            Mix {
                format: Format::Wav,
                rate,
                mono,
                bits,
                ..Default::default()
            }
            .export(&p, &wav_path, &Progress::default())?;
            let wav = Sample::decode(std::fs::read(&wav_path)?, usize::MAX)?;
            for format in [Format::Flac, Format::Aiff] {
                let path = folder
                    .path()
                    .join(format!("out-{mono}-{bits}-{rate}.{}", format.ext()));
                Mix {
                    format,
                    rate,
                    mono,
                    bits,
                    ..Default::default()
                }
                .export(&p, &path, &Progress::default())?;
                let got = Sample::decode(std::fs::read(&path)?, usize::MAX)?;
                assert_eq!(got.rate, wav.rate);
                assert_eq!(got.frames, wav.frames, "{format:?} {mono} {bits} {rate}");
            }
        }
        Ok(())
    }
}
