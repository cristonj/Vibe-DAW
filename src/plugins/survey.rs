//! Load many VST 3 bundles, each in a process of its own. A plug-in that
//! crashes or never answers there is named, and the rest continue.

use super::{Entry, inspect};
use crate::files;
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Starts Vibe as a check of one bundle: the bundle, then where to write.
pub(crate) const FLAG: &str = "--scan-plugin";
/// Some plug-ins unpack their sounds the first time they load.
const PATIENCE: Duration = Duration::from_secs(45);
const AT_ONCE: usize = 3;

/// The other process. Its answer goes to a file: plug-ins print as they like.
pub(crate) fn check() -> Result<()> {
    let mut args = std::env::args_os().skip(2);
    let bundle = PathBuf::from(args.next().context("No plug-in to check")?);
    let answer = PathBuf::from(args.next().context("Nowhere to answer")?);
    #[cfg(windows)]
    // SAFETY: sets this process's own error mode. A crash then ends it without a dialog.
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::*;
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
    // Vibe may be gone by the time this one hangs.
    std::thread::spawn(|| {
        std::thread::sleep(PATIENCE * 2);
        std::process::exit(1);
    });
    let found = inspect(&bundle).map_err(|e| format!("{e:#}"));
    std::fs::write(answer, serde_json::to_vec(&found)?)?;
    Ok(())
}

fn command(bundle: &Path, answer: &Path) -> Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(FLAG).arg(bundle).arg(answer);
    Ok(command)
}

/// What one bundle holds, from a process that may crash or hang.
fn ask(
    mut command: Command,
    answer: &Path,
    patience: Duration,
    stop: &AtomicBool,
) -> Result<Vec<Arc<Entry>>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let late = start.elapsed() > patience;
        if late || stop.load(Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            ensure!(!late, "It did not answer");
            anyhow::bail!("Stopped")
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    ensure!(status.success(), "It crashed while loading");
    let data = files::read_limited(answer, 16 * 1024 * 1024).context("It gave no answer")?;
    let found: std::result::Result<Vec<Arc<Entry>>, String> = serde_json::from_slice(&data)?;
    found.map_err(anyhow::Error::msg)
}

/// How far a survey is, and how to end it early.
#[derive(Default)]
pub(crate) struct Progress {
    pub done: AtomicUsize,
    pub stop: AtomicBool,
}

/// What loaded, and the bundles that did not with the reason.
pub(crate) type Survey = (Vec<Arc<Entry>>, Vec<(PathBuf, String)>);

/// Loads every bundle in `paths`. It returns when all are done or stopped.
pub(crate) fn survey(paths: &[PathBuf], progress: &Progress) -> Result<Survey> {
    survey_with(paths, progress, PATIENCE, command)
}
fn survey_with(
    paths: &[PathBuf],
    progress: &Progress,
    patience: Duration,
    command: impl Fn(&Path, &Path) -> Result<Command> + Sync,
) -> Result<Survey> {
    let folder = tempfile::tempdir()?;
    let next = AtomicUsize::new(0);
    let all = Mutex::new(Survey::default());
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(paths.len()) {
            scope.spawn(|| {
                while !progress.stop.load(Relaxed) {
                    let i = next.fetch_add(1, Relaxed);
                    let Some(path) = paths.get(i) else { break };
                    let answer = folder.path().join(format!("{i}.json"));
                    let found = command(path, &answer)
                        .and_then(|c| ask(c, &answer, patience, &progress.stop));
                    if progress.stop.load(Relaxed) && found.is_err() {
                        break;
                    }
                    let mut all = all.lock().unwrap();
                    match found {
                        Ok(entries) => all.0.extend(entries),
                        Err(e) => all.1.push((path.clone(), e.to_string())),
                    }
                    progress.done.fetch_add(1, Relaxed);
                }
            });
        }
    });
    let mut all = all.into_inner().unwrap();
    all.1.sort();
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays the other process when a survey test starts this program again.
    #[test]
    fn stand_in() {
        let Ok(answer) = std::env::var("VIBE_SURVEY_ANSWER") else {
            return;
        };
        match std::env::var("VIBE_SURVEY_KIND").unwrap().as_str() {
            "hangs" => std::thread::sleep(Duration::from_secs(60)),
            "crashes" => std::process::abort(),
            name => {
                let entry = Entry {
                    path: "C:/a.vst3".into(),
                    uid: "a".repeat(32),
                    name: name.into(),
                    instrument: false,
                    controls: vec![],
                    programs: None,
                };
                let found: std::result::Result<_, String> = Ok(vec![entry]);
                std::fs::write(answer, serde_json::to_vec(&found).unwrap()).unwrap();
            }
        }
    }
    #[test]
    fn a_bundle_that_crashes_or_hangs_is_named_and_the_rest_load() {
        let paths: Vec<PathBuf> = ["hangs", "crashes", "Echo", "Reverb", "Drive"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let progress = Progress::default();
        let patience = Duration::from_secs(8);
        let (found, failed) = survey_with(&paths, &progress, patience, |path, answer| {
            let mut c = Command::new(std::env::current_exe()?);
            c.args(["--exact", "plugins::survey::tests::stand_in"])
                .env("VIBE_SURVEY_KIND", path)
                .env("VIBE_SURVEY_ANSWER", answer);
            Ok(c)
        })
        .unwrap();
        let mut names: Vec<_> = found.iter().map(|e| e.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Drive", "Echo", "Reverb"]);
        assert_eq!(progress.done.load(Relaxed), 5);
        let failed: Vec<_> = failed
            .iter()
            .map(|f| (f.0.to_str().unwrap(), f.1.as_str()))
            .collect();
        let wanted = [
            ("crashes", "It crashed while loading"),
            ("hangs", "It did not answer"),
        ];
        assert_eq!(failed, wanted);
    }
}
