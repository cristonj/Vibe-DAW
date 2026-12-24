//! One export at a time, shown in the footer while everything else stays usable.

use super::*;
use crate::work::{Progress, Work};

#[derive(Default)]
pub(super) struct Exports {
    job: Option<Work<String>>,
    /// Where the running export goes.
    target: PathBuf,
    /// The finished file or folder, while the footer offers to show it.
    pub done: Option<PathBuf>,
    /// The message about it has not been shown yet.
    fresh: bool,
    /// Vibe was asked to close and waits for an answer or for the export.
    pub leaving: bool,
}
impl Exports {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn cancel(&self) {
        if let Some(job) = &self.job {
            job.progress.cancel();
        }
    }
    /// A new message was put up. Another one than the export's replaces its button.
    pub fn announced(&mut self) {
        if !std::mem::take(&mut self.fresh) {
            self.done = None;
        }
    }
    pub fn text(&self) -> Option<String> {
        let job = self.job.as_ref()?;
        Some(if job.progress.stopped() {
            format!("{} · Stopping…", job.label)
        } else {
            format!("{} · {}%", job.label, job.progress.percent())
        })
    }
}
/// Open a file in the program that handles it.
pub(super) fn launch(path: &Path) -> std::io::Result<()> {
    use std::process::Command;
    #[cfg(windows)]
    let program = "explorer.exe";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let program = "xdg-open";
    let mut child = Command::new(program).arg(path).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
/// Show a file selected in its folder, or open a folder.
pub(super) fn reveal(path: &Path) -> std::io::Result<()> {
    use std::process::Command;
    let mut cmd;
    #[cfg(windows)]
    {
        cmd = Command::new("explorer.exe");
        if path.is_file() {
            cmd.arg("/select,");
        }
        cmd.arg(path);
    }
    #[cfg(target_os = "macos")]
    {
        cmd = Command::new("open");
        if path.is_file() {
            cmd.arg("-R");
        }
        cmd.arg(path);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        cmd = Command::new("xdg-open");
        cmd.arg(match path.parent() {
            Some(folder) if path.is_file() => folder,
            _ => path,
        });
    }
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
impl Studio {
    /// `write` returns what the footer says when it is done.
    pub(super) fn start_export(
        &mut self,
        label: &str,
        target: PathBuf,
        write: impl FnOnce(&Project, &Path, &Progress) -> Result<String> + Send + 'static,
    ) {
        if self.exports.busy() {
            self.status = format!("Finish or cancel {} first", self.exports.label());
            return;
        }
        let song = self.project.clone();
        let path = target.clone();
        self.exports.target = target;
        self.exports.done = None;
        self.exports.job = Some(Work::spawn(label, move |p| write(&song, &path, p)));
    }
    pub(super) fn poll_export(&mut self, ctx: &Context) {
        let Some(job) = &self.exports.job else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        let Some(result) = job.poll() else { return };
        let stopped = job.progress.stopped();
        self.exports.job = None;
        match result {
            Ok(text) => {
                self.status = text;
                self.failure = None;
                self.exports.done = Some(std::mem::take(&mut self.exports.target));
                self.exports.fresh = true;
            }
            Err(_) if stopped => self.status = "Export cancelled".into(),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        if std::mem::take(&mut self.exports.leaving) {
            self.queue(Action::Close);
        }
    }
    /// Closing waits until a cancelled export has cleaned up after itself.
    pub(super) fn leave_export(&mut self, ctx: &Context) {
        if !self.exports.leaving {
            return;
        }
        let text = self.exports.text().unwrap_or_default();
        Modal::new("export-close".into()).show(ctx, |ui| {
            ui.set_width(330.);
            ui.heading("Export still running");
            ui.label(text);
            ui.horizontal(|ui| {
                if ui.ink_button("Cancel export and close").clicked() {
                    self.exports.cancel();
                }
                if ui.ink_button("Keep exporting").clicked()
                    || ui.input(|i| i.key_pressed(Key::Escape))
                {
                    self.exports.leaving = false;
                }
            });
        });
    }
}
impl Exports {
    fn label(&self) -> &str {
        self.job.as_ref().map_or("the export", |j| &j.label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn studio(ctx: &Context) -> Studio {
        Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()))
    }
    fn wait(s: &mut Studio, ctx: &Context) {
        while s.exports.busy() {
            s.poll_export(ctx);
            std::thread::yield_now();
        }
    }
    #[test]
    fn a_cancelled_export_leaves_nothing_and_can_close() {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        let (go, ready) = mpsc::channel::<()>();
        s.start_export("WAV", path, move |song, path, p| {
            ready.recv()?;
            audio::MixOptions::default().export(song, path, p)?;
            Ok("Exported".into())
        });
        assert_eq!(s.exports.text().unwrap(), "WAV · 0%");
        s.start_export("MP3", "other".into(), |_, _, _| unreachable!());
        assert_eq!(s.status, "Finish or cancel WAV first");
        s.exports.leaving = true;
        s.exports.cancel();
        go.send(()).unwrap();
        wait(&mut s, &ctx);
        assert_eq!(s.status, "Export cancelled");
        assert!(s.error.is_none() && s.exports.done.is_none());
        assert!(matches!(s.action, Some(Action::Close)));
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
    #[test]
    fn a_finished_export_says_where_it_is() {
        let ctx = Context::default();
        let mut s = studio(&ctx);
        s.project = Project::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        s.start_export("WAV", path.clone(), |song, path, p| {
            audio::MixOptions::default().export(song, path, p)?;
            assert!(p.get() > 0.9);
            Ok("Exported song.wav".into())
        });
        wait(&mut s, &ctx);
        assert_eq!(s.error, None);
        assert_eq!(s.exports.done.as_deref(), Some(path.as_path()));
        assert!(path.is_file());
    }
}
