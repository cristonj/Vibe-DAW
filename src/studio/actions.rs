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
        self.show_track(0);
        self.dock = Dock::Editor;
        self.zoom = 1.;
        self.lane = Default::default();
        self.rack = Default::default();
        self.inserts = Default::default();
        self.edits.take();
        self.heard.clear();
        self.stop();
        self.seek(0.);
        self.clear_status();
    }
    pub(super) fn changed(&mut self) {
        self.history.enforce_budget(&self.project.samples);
        self.clear_tab_redo();
        self.projects.edited();
        self.repair_selection();
        self.dirty = self.baseline.as_ref() != Some(&self.project);
        self.producer.invalidate();
        self.refresh_playback();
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
                if self.step_creation(matches!(a, Action::Redo)) {
                    return Ok(());
                }
                let focus = self.editor_selection();
                let old = self.project.clone();
                self.history.versions.flush();
                if let Some(back) =
                    self.history
                        .step(&mut self.project, focus, matches!(a, Action::Redo))
                {
                    if back.version.is_none() {
                        self.history.versions.edit(&old, &self.project, None);
                    }
                    let place = (self.track, self.clip);
                    let view = (self.pitch_top, self.roll_focus);
                    let lanes = std::mem::take(&mut self.drum_lanes);
                    self.select(back.primary.track, back.primary.clip);
                    if place == (self.track, self.clip) {
                        // The rows stay where the eyes are.
                        (self.pitch_top, self.roll_focus) = view;
                        self.drum_lanes = lanes;
                    }
                    self.picked = back.primary.picked;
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
                let dialog = Dialog::file()
                    .filter(
                        "All supported projects",
                        &["vibe", "dawproject", "als", "rpp", "mmp", "mmpz"],
                    )
                    .filter("Vibe project", &["vibe"])
                    .filter("Other DAW projects", files::exchange::EXTENSIONS);
                self.ask_path(dialog, |s, path| {
                    s.open(&path);
                    Ok(())
                })
            }
            Action::New
            | Action::SwitchProject(_)
            | Action::CloseProject
            | Action::Thread(..)
            | Action::NewThread(_)
            | Action::StopThread(..)
            | Action::Demo
            | Action::Fork => self.workspace_action(a),
            Action::Save | Action::SaveAs => {
                self.save(matches!(a, Action::SaveAs), None);
            }
            Action::Import => {
                let dialog = Dialog::files().filter("Audio or MIDI", &super::library::PLAYABLE);
                self.ask(dialog, |s, paths| s.import(paths))
            }
            Action::ExportProject => {
                let dialog = dialog("Vibe project", "vibe", &self.project.name);
                self.ask_path(dialog, |s, path| s.export_project(&path))
            }
            Action::Wav => self.mix.open = true,
            scope @ (Action::Midi | Action::MidiTrack | Action::MidiClip) => {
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
                let dialog = dialog("MIDI", "mid", &self.project.name);
                self.ask_path(dialog, move |s, path| {
                    midi::export(&song, &path)?;
                    s.status = format!("Exported · {}", path.display());
                    Ok(())
                })
            }
            Action::Close => self.closing = true,
        }
        Ok(())
    }
}

impl Studio {
    pub(super) fn producer_action(
        &mut self,
        command: crate::producer::actions::Action,
    ) -> Result<()> {
        use crate::producer::actions::{Action as A, Export};
        match command {
            A::Play { from, to, tracks } => {
                if let Some(b) = from {
                    self.seek(b.clamp(0., self.project.beats()))
                }
                self.open_player();
                if let Some(player) = &self.player {
                    let mut p = self.project.clone();
                    if let Some(ids) = tracks {
                        for (i, t) in p.tracks.iter_mut().enumerate() {
                            t.solo = ids.contains(&i)
                        }
                    }
                    if to.is_some() {
                        p.repeat = false
                    }
                    if !self.playing {
                        self.play_origin = self.beat;
                    }
                    self.playing = true;
                    self.producer.audition_end = to;
                    player.update(&p, self.beat, true);
                }
            }
            A::Stop => self.stop(),
            A::Seek { beat } => self.seek(beat.clamp(0., self.project.beats())),
            A::Loop { enabled, from, to } => {
                let old = self.project.clone();
                let mut p = old.clone();
                p.repeat = enabled;
                p.loop_start = from.unwrap_or(p.loop_start);
                p.loop_end = to.unwrap_or(p.loop_end);
                p.validate()?;
                self.history.versions.edit(&old, &p, None);
                self.history.record(old, self.editor_selection(), false);
                self.project = p;
                self.changed();
            }
            A::Undo => self.perform(Action::Undo)?,
            A::Redo => self.perform(Action::Redo)?,
            A::Alternative {
                name,
                base,
                song,
                thread,
            } => {
                self.history.versions.alternative(name, base, song, thread);
                self.history.versions.open = true;
            }
            A::SaveVersion { name } => {
                let v = &mut self.history.versions;
                v.proposal = Some((crate::versions::Author::Musician, name));
                v.edit(&self.project, &self.project, None);
            }
            a @ A::Branch { .. } => crate::producer::actions::branch_first(
                &mut vec![a],
                &mut self.history.versions,
                &self.project,
            ),
            A::Switch { name } => {
                let v = &mut self.history.versions;
                v.apply("switch", name, &self.project)
            }
            A::Tag { name } => {
                let v = &mut self.history.versions;
                v.change("tag".into(), name, "HEAD".into(), &self.project)
            }
            A::RestoreVersion { title } => {
                let v = &mut self.history.versions;
                let hash = v
                    .rows
                    .iter()
                    .find(|(_, c)| c.summary == title)
                    .map(|(h, _)| h.clone())
                    .ok_or_else(|| anyhow::anyhow!("Version unavailable"))?;
                v.restore(hash)
            }
            A::Export { kind } => match kind {
                Export::Mix => self.perform(Action::Wav)?,
                Export::Midi => self.perform(Action::Midi)?,
                Export::Stems => {
                    if !self.exports.busy() {
                        self.ask_stem_folder()
                    }
                }
            },
            A::ImportAudio => self.perform(Action::Import)?,
            A::Record { track } => {
                if let Some(i) = track {
                    self.select(i, None)
                }
                self.open_recording()
            }
            A::Select { track, clip } => self.select(track, clip),
            A::Open { panel, track, clip } => {
                if let Some(i) = track {
                    self.select(i, clip)
                }
                match panel.as_str() {
                    "settings" => self.settings_open = true,
                    "recording" => self.open_recording(),
                    "lyrics" => self.dock = Dock::Cues,
                    "piano_roll" => {
                        self.dock = Dock::Editor;
                        self.panes.collapsed = false
                    }
                    "mixer" => {
                        self.dock = Dock::Mixer;
                        self.panes.collapsed = false
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
