//! Dispatch queued commands and track unsaved project changes.

use super::*;

impl Studio {
    #[cfg(test)]
    pub(super) fn reset(&mut self, p: Project, path: Option<PathBuf>) {
        self.project = p;
        self.baseline = Some(self.project.clone());
        self.path = path;
        self.projects.unlink();
        self.dirty = false;
        self.history = History::default();
        self.selected_cue = 0;
        self.producer.clear_project();
        self.select(0, None);
        self.repair_selection();
        self.select(self.track, self.clip);
        self.dock = Dock::Editor;
        self.zoom = 1.;
        self.lane = Default::default();
        self.inserts = Default::default();
        self.stop();
        self.status.clear();
    }
    pub(super) fn changed(&mut self) {
        self.projects.edited();
        self.repair_selection();
        self.dirty = self.baseline.as_ref() != Some(&self.project);
        if self.producer.invalidate() {
            if self.auditioning {
                self.preview_changes(false)
            }
            self.status = "Project changed · earlier Producer edits stay separate".into()
        }
        if self.playing
            && let Some(player) = &self.player
        {
            player.refresh(&self.project, self.beat, false)
        }
    }
    pub fn queue(&mut self, a: Action) {
        self.action = Some(a)
    }
    pub(super) fn perform(&mut self, a: Action) -> Result<()> {
        match a {
            Action::Revert(id) => {
                if let Some(h) = self.history.versions.turn(id) {
                    self.history.versions.restore(h)
                }
            }
            Action::Undo | Action::Redo => {
                let focus = self.editor_selection();
                let old = self.project.clone();
                self.history.versions.flush();
                if let Some(back) =
                    self.history
                        .step(&mut self.project, focus, matches!(a, Action::Redo))
                {
                    self.history.versions.edit(&old, &self.project, None);
                    self.select(back.primary.track, back.primary.clip);
                    self.note = back.primary.note;
                    self.notes_selected = back.notes;
                    self.clips_selected = back.clips;
                    self.changed()
                }
            }
            Action::OpenCloud => self.open_received()?,
            Action::Open if self.dropped.is_some() => {
                let file = self.dropped.take().unwrap();
                self.open(&file)
            }
            Action::Open => {
                if let Some(path) = FileDialog::new()
                    .add_filter("Vibe project", &["vibe"])
                    .pick_file()
                {
                    self.open(&path)
                }
            }
            Action::New
            | Action::SwitchProject(_)
            | Action::CloseProject
            | Action::Thread(..)
            | Action::NewThread(_)
            | Action::StopThread(..)
            | Action::Demo
            | Action::Fork
            | Action::ForkResult => self.workspace_action(a),
            Action::Save | Action::SaveAs => {
                self.save(matches!(a, Action::SaveAs), None);
            }
            Action::Import => {
                if let Some(path) = FileDialog::new()
                    .add_filter(
                        "Audio or MIDI",
                        &["wav", "flac", "mp3", "ogg", "m4a", "mid", "midi"],
                    )
                    .pick_file()
                {
                    self.import(&path)?
                }
            }
            Action::Wav => {
                if self.exporting.is_none()
                    && let Some(path) = dialog("Stereo mix", "wav", &self.project.name)
                {
                    let p = self.project.clone();
                    let (tx, rx) = mpsc::channel();
                    self.exporting = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(
                            audio::export(&p, &path)
                                .map(|_| format!("Exported · {}", path.display())),
                        );
                    });
                }
            }
            scope @ (Action::Midi | Action::MidiTrack | Action::MidiClip) => {
                if let Some(path) = dialog("MIDI", "mid", &self.project.name) {
                    let mut song = self.project.clone();
                    if !matches!(scope, Action::Midi) {
                        let mut t = song.tracks[self.track].clone();
                        if matches!(scope, Action::MidiClip) {
                            let c = self
                                .selected()
                                .ok_or_else(|| anyhow::anyhow!("Select a MIDI clip"))?
                                .clone();
                            t.clips = vec![c].into();
                        }
                        song.tracks = vec![t];
                    }
                    midi::export(&song, &path)?;
                    self.status = format!("Exported · {}", path.display())
                }
            }
            Action::Close => self.closing = true,
        }
        Ok(())
    }
}
