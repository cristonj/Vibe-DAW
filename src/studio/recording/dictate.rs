//! Reuse the recording engine, but never insert or monitor a dictation take.
use super::input::{self, Capture, Route};
use anyhow::{Context, Result, ensure};
use std::{
    process::Command,
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};

pub(crate) fn dictate(
    stop: Receiver<()>,
    ready: impl Fn(),
    processing: impl Fn(),
) -> Result<String> {
    ensure!(
        cfg!(windows) || std::env::var_os("VIBE_WHISPER_MODEL").is_some(),
        "Local dictation requires whisper-cli and VIBE_WHISPER_MODEL set to a local model file."
    );
    let input = input::inputs()?.remove(0);
    let limit = input.config.sample_rate().0 as usize * 90;
    let capture = Capture::start(input, Route::default(), limit, false, None)?;
    let mut listening = false;
    let take = loop {
        if !listening && capture.ready() {
            ready();
            listening = true;
        }
        match stop.try_recv() {
            Ok(()) => capture.finish(true),
            Err(TryRecvError::Disconnected) => anyhow::bail!("Dictation cancelled"),
            _ => {}
        }
        match capture.result.recv_timeout(Duration::from_millis(30)) {
            Ok(result) => break result?.context("No speech recorded")?,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => anyhow::bail!("Microphone stopped"),
        }
    };
    processing();
    let wav = crate::producer::attachments::mono_wav(&take.sample.frames, take.sample.rate, 16000)?;
    transcribe(&wav)
}

fn transcribe(wav: &[u8]) -> Result<String> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("speech.wav");
    std::fs::write(&file, wav)?;
    let mut command = if let Some(model) = std::env::var_os("VIBE_WHISPER_MODEL") {
        let mut c = Command::new(
            std::env::var_os("VIBE_WHISPER_CLI").unwrap_or_else(|| "whisper-cli".into()),
        );
        c.arg("-m")
            .arg(model)
            .args(["-l", "auto", "-nt", "-np", "-f"])
            .arg(&file);
        c
    } else {
        #[cfg(not(windows))]
        anyhow::bail!("Set VIBE_WHISPER_MODEL to a local Whisper model.");
        #[cfg(windows)]
        {
            let mut c = Command::new(
                std::path::PathBuf::from(
                    std::env::var_os("SystemRoot").context("Missing Windows folder")?,
                )
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
            );
            c.env("VIBE_DICTATION_FILE", &file).args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Speech
$engine=[System.Speech.Recognition.SpeechRecognitionEngine]::new()
try {
    $engine.LoadGrammar([System.Speech.Recognition.DictationGrammar]::new())
    $engine.SetInputToWaveFile($env:VIBE_DICTATION_FILE)
    # The recognizer detaches a WAV at EOF, including after a successful phrase.
    $read=$false
    try {
        while($phrase=$engine.Recognize([TimeSpan]::FromSeconds(90))) {
            $phrase.Text
            $read=$true
        }
    } catch [InvalidOperationException] { if (!$read) { throw } }
} finally { $engine.Dispose() }
"#,
            ]);
            c
        }
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command
        .output()
        .context("Could not start the local speech recognizer")?;
    ensure!(
        output.status.success(),
        "Local transcription failed. Check the installed speech language or Whisper model."
    );
    let text = String::from_utf8(output.stdout)?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    ensure!(
        !text.is_empty(),
        "No speech recognized. Try again closer to the microphone."
    );
    Ok(text)
}
