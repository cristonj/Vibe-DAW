//! Coordinate file dialogs, background project I/O and save completion.

use super::workspace::recovery::{Stamp, stamp};
use super::*;
use anyhow::ensure;

pub(super) enum Finished {
    Exported(PathBuf),
    /// Pages for the program that prints them.
    Printed(PathBuf),
    Opened(Project, PathBuf, bool, Option<Stamp>, Option<String>),
    Imported(import::Added),
    MidiTempo(import::Request),
    Saved(PathBuf, Option<Action>, Option<Stamp>, Option<Project>),
}
pub(super) struct FileJob {
    snapshot: Project,
    result: Receiver<Result<Finished>>,
    pub(super) label: &'static str,
    pub(super) reading: bool,
}

impl Studio {
    pub(super) fn file_job(
        &mut self,
        label: &'static str,
        reading: bool,
        work: impl FnOnce(Project) -> Result<Finished> + Send + 'static,
    ) {
        let (tx, result) = mpsc::channel();
        let project = self.project.clone();
        // The snapshot is also the save baseline, even if the user keeps editing.
        self.file_job = Some(FileJob {
            snapshot: project.clone(),
            result,
            label,
            reading,
        });
        std::thread::spawn(move || {
            let _ = tx.send(work(project));
        });
    }
    pub(super) fn export_score(&mut self, path: PathBuf, options: score::Score) {
        self.file_job("Exporting sheet music…", false, move |p| {
            score::save(&path, &p, &options)?;
            Ok(Finished::Exported(path))
        })
    }
    /// Writes the pages, then opens them to print unless they were saved to keep.
    pub(super) fn export_pages(&mut self, path: PathBuf, options: score::Score, print: bool) {
        self.file_job("Exporting sheet music…", false, move |p| {
            if let Some(folder) = path.parent().filter(|_| print) {
                std::fs::create_dir_all(folder)?;
            }
            score::save_pdf(&path, &p, &options)?;
            Ok(if print {
                Finished::Printed(path)
            } else {
                Finished::Exported(path)
            })
        })
    }
    /// Writes a separate copy. The open song keeps its own file, link and unsaved state.
    pub(super) fn export_project(&mut self, path: &Path) -> Result<()> {
        let path = std::path::absolute(path)?;
        ensure!(
            self.key_in_use(&thread_store::Key::local(&path)).is_none(),
            "That file is open in Vibe. Choose another name for the exported copy."
        );
        self.file_job("Exporting project…", false, move |p| {
            files::save(&p, &path)?;
            Ok(Finished::Exported(path))
        });
        Ok(())
    }
    pub(super) fn legacy_notice(&mut self) {
        self.baseline = None;
        self.dirty = true;
        self.status = "Web import · Working on a local copy".into();
        let missing = self
            .project
            .cues
            .iter()
            .filter(|c| c.text.starts_with("Missing web audio"))
            .count();
        let mut message = String::from(
            "Opened a copy of your web project. Instruments may sound different. Vibe skips web effects and warping, adjusts values to desktop limits and omits invalid or trimmed notes.",
        );
        if missing != 0 {
            let noun = if missing == 1 { "clip" } else { "clips" };
            message.push_str(&format!("\n\n{missing} {noun} had missing or unreadable audio. See Notes & lyrics for the marked positions."));
        }
        self.error = Some(message);
    }
    pub(super) fn open(&mut self, path: &Path) {
        if let Some(i) = self.key_in_use(&thread_store::Key::local(path)) {
            self.switch_project(i);
            self.workspace.browser = false;
            return;
        }
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        self.file_job("Opening project…", true, move |_| {
            let before = stamp(&path);
            let (p, legacy, notice) = if files::exchange::supports(&path) {
                let (p, msg) = files::exchange::read(&path)?;
                (p, false, Some(msg))
            } else {
                let (p, legacy) = files::load(&path)?;
                (p, legacy, None)
            };
            ensure!(before == stamp(&path), "The file changed while opening");
            Ok(Finished::Opened(p, path, legacy, before, notice))
        });
    }
    pub(super) fn save(&mut self, save_as: bool, then: Option<Action>) {
        if !save_as && self.projects.awaiting_link() {
            if let Err(e) = self.projects.open_cloud() {
                self.error = Some(e.to_string());
            }
            return;
        }
        if !save_as && self.projects.linked() {
            self.save_cloud(false, then);
            return;
        }
        match self.path.clone().filter(|_| !save_as) {
            Some(path) => self.save_to(path, then),
            None => {
                let dialog = dialog("Vibe project", "vibe", &self.project.name);
                // Closing or switching after the save waits for the answer too.
                self.ask_path(dialog, move |s, path| {
                    if save_as && s.projects.saving() {
                        s.stop_waiting();
                    }
                    s.save_to(path, then);
                    Ok(())
                })
            }
        }
    }
    fn save_to(&mut self, path: PathBuf, then: Option<Action>) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if self
            .key_in_use(&thread_store::Key::local(&path))
            .is_some_and(|i| i != self.project_index())
        {
            self.error = Some("That file is open in another tab. Choose another name.".into());
            return;
        }
        self.pending = None;
        let expected = (self.path.as_ref() == Some(&path))
            .then(|| self.disk_stamp())
            .flatten();
        self.file_job("Saving project…", false, move |mut p| {
            let optimized = files::optimize_samples(&mut p);
            let image = files::SaveCache::default().prepare(&p)?;
            let backup_dir = optimized.then(|| path.parent().unwrap_or(Path::new(".")));
            files::save_with_backup(&image, &p, &path, backup_dir, || {
                ensure!(expected.is_none() || stamp(&path) == expected,
                    "Another app changed this song. Save a copy or reopen the updated file before merging.");
                Ok(())
            })?;
            Ok(Finished::Saved(
                path.clone(),
                then,
                stamp(&path),
                optimized.then_some(p),
            ))
        })
    }
    pub(super) fn poll_files(&mut self, ctx: &Context) {
        let Some(job) = &self.file_job else {
            return;
        };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(25));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("File worker stopped unexpectedly"))
            }
        };
        let job = self.file_job.take().unwrap();
        if job.reading && self.project != job.snapshot {
            self.error=Some("Project changed during loading. Your latest edits are still here. Try importing again.".into());
            return;
        }
        match result {
            Err(e) => {
                self.dropped = None;
                self.error = Some(format!("{} {e:#}", job.label))
            }
            Ok(Finished::Exported(path)) => self.status = format!("Exported · {}", path.display()),
            Ok(Finished::Printed(path)) => match exports::launch(&path) {
                Ok(()) => self.status = "Opened the pages to print".into(),
                Err(e) => self.error = Some(format!("Vibe couldn’t open the pages. {e}")),
            },
            Ok(Finished::Saved(path, then, stamp_at_save, optimized)) => {
                let mut snapshot = job.snapshot;
                if let Some(saved) = optimized {
                    files::adopt_optimized(&mut self.project, &snapshot, &saved);
                    snapshot = saved;
                }
                self.status = format!("Saved · {}", path.display());
                self.projects.unlink();
                self.projects.recent.remember(&path);
                self.bind_threads(thread_store::Key::local(&path), false);
                self.history.versions.saved(&path, &snapshot);
                self.path = Some(path);
                self.note_disk_stamp(stamp_at_save);
                self.baseline = Some(snapshot);
                self.dirty = self.baseline.as_ref() != Some(&self.project);
                // If editing continued during the write, the normal unsaved check runs again.
                if let Some(next) = then {
                    self.queue(next);
                }
            }
            Ok(Finished::Opened(p, path, legacy, seen, notice)) => {
                self.projects.recent.remember(&path);
                let copy = legacy
                    || !path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("vibe"));
                self.open_project(p, (!copy).then_some(path));
                if !copy {
                    self.note_disk_stamp(seen);
                } else {
                    self.dirty = true;
                    self.baseline = None;
                }
                if let Some(msg) = notice {
                    self.status = msg;
                } else if legacy {
                    self.legacy_notice();
                }
            }
            Ok(Finished::Imported(added)) => self.finish_import(added),
            Ok(Finished::MidiTempo(request)) => {
                self.question = Some(import::Question::MidiTempo(request));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn finish(s: &mut Studio, ctx: &Context) {
        let timeout = std::time::Instant::now() + Duration::from_secs(5);
        while s.file_job.is_some() {
            s.poll_files(ctx);
            assert!(std::time::Instant::now() < timeout);
            std::thread::yield_now();
        }
    }
    #[test]
    fn web_import_needs_save_even_after_undo() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("web.vibe");
        std::fs::write(
            &path,
            r#"{"format":"vibe-project","version":1,"project":{"name":"Web","bpm":108,"tracks":[],"annotations":[]},"samples":[]}"#,
        )?;
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        s.open(&path);
        finish(&mut s, &ctx);
        assert!(s.dirty && s.path.is_none());
        assert!(!s.error.as_deref().unwrap().contains("embedded audio"));
        s.error = None;
        s.history.record(s.project.clone(), s.selection(), false);
        s.project.bpm = 104.;
        s.changed();
        s.perform(Action::Undo)?;
        assert_eq!(s.project.bpm, 108.);
        assert!(s.dirty && s.path.is_none());
        s.path = Some(dir.path().join("desktop.vibe"));
        s.save(false, None);
        finish(&mut s, &ctx);
        assert!(!s.dirty);
        assert!(files::load(&path)?.1);
        Ok(())
    }
    #[test]
    fn choosing_a_name_saves_and_then_goes_on() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("named.vibe");
        let ctx = Context::default();
        let frame = eframe::Frame::_new_kittest();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        s.pending = Some(Action::Close);
        s.save(false, Some(Action::Close));
        s.poll_picker(&ctx, &frame);
        assert!(s.file_job.is_none() && s.pending.is_some());
        let answer = s.picker.answer.take().unwrap();
        answer.send(vec![path.clone()]).unwrap();
        s.poll_picker(&ctx, &frame);
        assert!(s.pending.is_none());
        finish(&mut s, &ctx);
        assert!(matches!(s.action, Some(Action::Close)) && !s.dirty);
        assert_eq!(files::load(&path)?.0, s.project);
        Ok(())
    }
    #[test]
    fn exported_projects_are_copies_that_leave_the_open_song_alone() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (own, copy) = (dir.path().join("own.vibe"), dir.path().join("copy.vibe"));
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        s.path = Some(own.clone());
        s.save(false, None);
        finish(&mut s, &ctx);
        s.project.bpm = 128.;
        s.changed();
        s.export_project(&copy)?;
        finish(&mut s, &ctx);
        assert!(s.error.is_none() && s.dirty);
        assert_eq!(s.path.as_ref(), Some(&own));
        assert_eq!(files::load(&copy)?.0, s.project);
        assert_eq!(files::load(&own)?.0.bpm, 96.);
        assert!(s.export_project(&own).is_err() && s.file_job.is_none());
        assert_eq!(files::load(&own)?.0.bpm, 96.);
        Ok(())
    }
    #[test]
    fn file_workers_preserve_newer_edits_and_never_mark_them_saved() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("demo.vibe");
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        s.path = Some(path.clone());
        s.save(false, Some(Action::Close));
        s.project.bpm = 128.;
        finish(&mut s, &ctx);
        assert!(s.dirty && !s.closing && matches!(s.action.take(), Some(Action::Close)));
        assert_eq!(files::load(&path)?.0.bpm, 96.);
        s.open(&path);
        assert!(s.file_job.is_none() && s.dirty && s.project.bpm == 128.);
        let copy = dir.path().join("another.vibe");
        std::fs::copy(&path, &copy)?;
        s.open(&copy);
        s.project.bpm = 141.;
        finish(&mut s, &ctx);
        assert!(s.error.take().is_some());
        assert_eq!(s.project.bpm, 141.);
        s.open(&copy);
        finish(&mut s, &ctx);
        assert_eq!(s.project.bpm, 96.);
        assert!(!s.dirty);
        s.open(&path);
        assert!(s.dirty && s.file_job.is_none());
        assert_eq!(s.project.bpm, 141.);
        assert_eq!(s.project_count(), 2);
        Ok(())
    }
}
