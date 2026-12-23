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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

fn render_frames(
    p: &Project,
    rate: u32,
    progress: Part,
    mut write_frame: impl FnMut([f32; 2]) -> Result<()>,
) -> Result<()> {
    let mut engine = Renderer::new(p, rate, false);
    engine.check_plugins()?;
    ensure!(
        engine.position < engine.end,
        "Place the playhead inside the song"
    );
    let frames = (engine.end + live::tail(p, rate)).max(1);
    let mut n = 0u64;
    while let Some(frame) = engine.next_offline() {
        if n.is_multiple_of(4096) {
            progress.step(n as f64 / frames as f64)?;
        }
        write_frame(frame)?;
        n += 1;
    }
    engine.check_plugins()?;
    progress.step(1.)
}

#[derive(Clone, Copy)]
pub(crate) struct Mix {
    pub format: Format,
    pub rate: u32,
    pub mono: bool,
    pub bits: u16,
    pub kbps: u16,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            format: Format::Wav,
            rate: EXPORT_RATE,
            mono: false,
            bits: 24,
            kbps: 192,
        }
    }
}
impl Mix {
    /// Roughly how large the file will be. Compressed formats depend on the music:
    /// FLAC shares and the encoders' drift from the asked bitrate are measured averages.
    pub fn bytes(self, p: &Project) -> u64 {
        let rate = f64::from(self.rate);
        let end = p.clock().seconds(f64::from(p.beats()));
        let seconds = end + live::tail(p, self.rate) as f64 / rate;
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
    pub fn export(self, p: &Project, path: &Path, progress: &Progress) -> Result<()> {
        use Format::*;
        ensure!(
            self.format.rates().contains(&self.rate),
            "Unsupported sample rate"
        );
        let channels = if self.mono { 1 } else { 2 };
        let pcm = |file: &mut std::fs::File, bits, part: Part| {
            let pcm = offline::Pcm {
                rate: self.rate,
                mono: self.mono,
                bits,
            };
            offline::write_pcm(BufWriter::new(file), p, pcm, 0., u64::MAX, part)
        };
        match self.format {
            Wav => return files::atomic(path, |f| pcm(f, self.bits, progress.whole())),
            Flac => {
                return files::atomic(path, |f| {
                    let mut w = files::flac::Writer::new(
                        BufWriter::new(f),
                        self.rate,
                        channels,
                        self.bits,
                    )?;
                    render_frames(p, self.rate, progress.whole(), |frame| w.write_frame(frame))?;
                    w.finalize()?;
                    Ok(())
                });
            }
            Aiff => {
                return files::atomic(path, |f| {
                    let mut w = files::aiff::Writer::new(
                        BufWriter::new(f),
                        self.rate,
                        channels,
                        self.bits,
                    )?;
                    render_frames(p, self.rate, progress.whole(), |frame| w.write_frame(frame))?;
                    w.finalize()?;
                    Ok(())
                });
            }
            Mp3 | Aac | Opus | Vorbis => {}
        }
        let exe = ffmpeg().context(
            "Install FFmpeg to export MP3, AAC, Opus or Vorbis, or choose WAV, FLAC or AIFF.",
        )?;
        let folder = tempfile::tempdir()?;
        let source = folder.path().join("render.wav");
        let dest = folder.path().join(format!("mix.{}", self.format.ext()));
        pcm(
            &mut std::fs::File::create(&source)?,
            32,
            // Encoding is quick beside the render and reports nothing.
            progress.part(0., 0.9),
        )?;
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
        cmd.args(["-nostdin", "-v", "error", "-i"])
            .arg(&source)
            .args(["-c:a", codec, "-b:a", &format!("{}k", self.kbps)]);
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
