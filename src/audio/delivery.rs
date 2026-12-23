//! Native WAV rendering. Optional formats use the musician's installed FFmpeg.
use super::*;
use crate::work::{Part, Progress};
use std::{
    io::{BufWriter, Read},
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
    pub fn rates(self) -> &'static [u32] {
        match self {
            Self::Opus => &[48000],
            Self::Mp3 | Self::Vorbis | Self::Aac => &[44100, 48000],
            _ => &[44100, 48000, 88200, 96000],
        }
    }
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
            Format::Flac if self.bits == 16 => pcm * 0.4,
            Format::Flac => pcm * 0.55,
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
        let pcm = |file: &mut std::fs::File, bits, part: Part| {
            let pcm = offline::Pcm {
                rate: self.rate,
                mono: self.mono,
                bits,
            };
            offline::write_pcm(BufWriter::new(file), p, pcm, 0., u64::MAX, part)
        };
        if self.format == Wav {
            return files::atomic(path, |f| pcm(f, self.bits, progress.whole()));
        }
        let exe = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute())
            .map(|dir| {
                dir.join(if cfg!(windows) {
                    "ffmpeg.exe"
                } else {
                    "ffmpeg"
                })
            })
            .find(|path| path.is_file())
            .context("Install FFmpeg on PATH or choose WAV, which works without FFmpeg.")?;
        let folder = tempfile::tempdir()?;
        let source = folder.path().join("render.wav");
        let dest = folder.path().join(format!("mix.{}", self.format.ext()));
        pcm(
            &mut std::fs::File::create(&source)?,
            if self.format.lossy() { 32 } else { self.bits },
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
            Flac => "flac",
            Mp3 => "libmp3lame",
            Opus => "libopus",
            Vorbis => "libvorbis",
            Aac => "aac",
            Aiff if self.bits == 24 => "pcm_s24be",
            Aiff => "pcm_s16be",
            Wav => unreachable!(),
        };
        cmd.args(["-nostdin", "-v", "error", "-i"])
            .arg(&source)
            .args(["-c:a", codec]);
        if self.format.lossy() {
            cmd.args(["-b:a", &format!("{}k", self.kbps)]);
        }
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
