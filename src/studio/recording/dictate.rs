//! Reuse the recording engine, but never insert or monitor what is said to Producer.
use super::input::{self, Capture, Route};
use crate::{
    files::Sample,
    producer::attachments::{File, mono_wav},
    speech::Stage,
};
use anyhow::{Context, Result, ensure};
use std::{
    process::Command,
    sync::Arc,
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};

/// The longest recording a provider is given to hear.
pub(crate) const RECORD_SECONDS: usize = 30;

/// Speech from the default microphone, as text.
pub(crate) fn dictate(
    stop: Receiver<()>,
    ready: impl Fn(),
    stage: impl Fn(Stage),
    cancel: &dyn Fn() -> bool,
) -> Result<String> {
    let take = capture(stop, 90, ready)?;
    stage(Stage::Listening(0.));
    let text = if let Some(model) = std::env::var_os("VIBE_WHISPER_MODEL") {
        whisper(&model, &mono_wav(&take.frames, take.rate, 16000)?)?
    } else {
        let words = crate::speech::words(&take.frames, take.rate, cancel, &stage)?;
        words.into_iter().map(|w| w.text + " ").collect()
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    ensure!(
        !text.is_empty(),
        "No speech recognized. Try again closer to the microphone."
    );
    Ok(text)
}
/// A hummed idea or a played riff, as a file for the draft.
pub(crate) fn record(
    stop: Receiver<()>,
    ready: impl Fn(),
    processing: impl Fn(),
    name: String,
) -> Result<File> {
    let take = capture(stop, RECORD_SECONDS, ready)?;
    processing();
    File::new(name, mono_wav(&take.frames, take.rate, 24000)?)
}

fn capture(stop: Receiver<()>, seconds: usize, ready: impl Fn()) -> Result<Arc<Sample>> {
    let input = input::inputs()?.remove(0);
    let limit = input.config.sample_rate().0 as usize * seconds;
    let capture = Capture::start(input, vec![Route::default()], limit, false, None, 0., None)?;
    let mut listening = false;
    loop {
        if !listening && capture.ready() {
            ready();
            listening = true;
        }
        match stop.try_recv() {
            Ok(()) => capture.finish(true),
            Err(TryRecvError::Disconnected) => anyhow::bail!("Recording cancelled"),
            _ => {}
        }
        match capture.result.recv_timeout(Duration::from_millis(30)) {
            Ok(result) => {
                let mut take = result?.context("Nothing was recorded")?;
                return Ok(take.samples.remove(0));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => anyhow::bail!("Microphone stopped"),
        }
    }
}

/// A whisper.cpp model someone set up themselves, for other languages.
fn whisper(model: &std::ffi::OsStr, wav: &[u8]) -> Result<String> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("speech.wav");
    std::fs::write(&file, wav)?;
    let mut command =
        Command::new(std::env::var_os("VIBE_WHISPER_CLI").unwrap_or_else(|| "whisper-cli".into()));
    command
        .arg("-m")
        .arg(model)
        .args(["-l", "auto", "-nt", "-np", "-f"])
        .arg(&file);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output().context("Could not start whisper-cli")?;
    ensure!(
        output.status.success(),
        "Local transcription failed. Check your Whisper model."
    );
    Ok(String::from_utf8(output.stdout)?)
}
