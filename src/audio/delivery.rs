//! Native WAV rendering. Optional formats use the musician's installed FFmpeg.
use super::*;
use std::{io::BufWriter, process::Command};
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
    pub fn export(self, p: &Project, path: &Path) -> Result<()> {
        use Format::*;
        ensure!(
            self.format.rates().contains(&self.rate),
            "Unsupported sample rate"
        );
        let pcm = |file: &mut std::fs::File, bits| {
            offline::write_pcm(
                BufWriter::new(file),
                p,
                self.rate,
                0.,
                u64::MAX,
                self.mono,
                bits,
            )
        };
        if self.format == Wav {
            if !self.mono && self.rate == EXPORT_RATE && self.bits == 16 {
                return offline::export(p, path);
            }
            return files::atomic(path, |f| pcm(f, self.bits));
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
        let output = cmd.arg(&dest).output()?;
        ensure!(
            output.status.success(),
            "FFmpeg could not encode {}. {}",
            self.format.label(),
            String::from_utf8_lossy(&output.stderr)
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
