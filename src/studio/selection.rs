//! Keep editor selection valid as tracks, clips and notes change.

use super::*;
use crate::edit::ClipId;

/// What a key such as Delete or Duplicate acts on.
#[derive(Debug, PartialEq)]
pub(crate) enum EditTarget {
    Nothing,
    Notes,
    Clips(Vec<ClipId>),
    Tracks(Vec<usize>),
}

impl Studio {
    pub(super) fn editor_selection(&self) -> EditorSelection {
        EditorSelection {
            version: None,
            primary: self.selection(),
            notes: self.notes_selected.clone(),
            clips: self.clips_selected.clone(),
        }
    }
    pub(super) fn selection(&self) -> Selection {
        Selection {
            track: self.track,
            clip: self.clip,
            note: self.note,
            picked: self.picked,
        }
    }
    pub fn select(&mut self, track: usize, clip: Option<usize>) {
        self.roll_focus = true;
        self.lane.master = false;
        self.drum_lanes.clear();
        self.track = track.min(self.project.tracks.len().saturating_sub(1));
        self.clip = clip.filter(|&i| {
            self.project
                .tracks
                .get(self.track)
                .is_some_and(|t| i < t.clips.len())
        });
        self.picked = if self.clip.is_some() {
            Picked::Clip
        } else {
            Picked::Nothing
        };
        self.notes_selected.clear();
        self.clips_selected.clear();
        self.tracks_selected.clear();
        self.note = None;
        self.drag = None;
        self.note_drag = None;
        self.sketch = None;
        self.eraser = None;
        if let Some(c) = self.selected() {
            let high = c.notes.iter().map(|n| n.pitch).max().unwrap_or(65) as i32;
            self.pitch_top = (high + 2).clamp(13, 127)
        }
    }
    /// Shows the first clip of a track without picking it.
    pub(crate) fn show_track(&mut self, track: usize) {
        self.select(track, Some(0));
        self.picked = Picked::Nothing;
    }
    pub(crate) fn edit_target(&self) -> EditTarget {
        if self.note.is_some() {
            return EditTarget::Notes;
        }
        if self.tracks_selected.len() > 1 {
            return EditTarget::Tracks(self.tracks_with(self.track));
        }
        match (self.picked, self.clip) {
            (Picked::Clip, Some(j)) => {
                EditTarget::Clips(self.clip_ids(self.track, j).into_iter().collect())
            }
            (Picked::Track, _) if self.track < self.project.tracks.len() => {
                EditTarget::Tracks(vec![self.track])
            }
            _ => EditTarget::Nothing,
        }
    }
    /// The picked clips, or the clip whose notes are being edited.
    pub(crate) fn target_clips(&self) -> Vec<ClipId> {
        match (self.edit_target(), self.clip) {
            (EditTarget::Clips(ids), _) => ids,
            (EditTarget::Notes, Some(j)) => self.clip_ids(self.track, j).into_iter().collect(),
            _ => vec![],
        }
    }
    /// Work inside the clip editor lets go of a picked track, so a second
    /// Delete never reaches the track behind the notes.
    pub(crate) fn release_track(&mut self) {
        if self.picked == Picked::Track {
            self.picked = Picked::Nothing;
        }
    }
    pub fn selected(&self) -> Option<&Clip> {
        self.project.tracks.get(self.track)?.clips.get(self.clip?)
    }
    pub fn selected_mut(&mut self) -> Option<&mut Clip> {
        self.project
            .tracks
            .get_mut(self.track)?
            .clips
            .get_mut(self.clip?)
    }
    /// The selected track and clip by identity.
    pub(crate) fn focused(&self) -> (Option<u64>, Option<u64>) {
        let t = self.project.tracks.get(self.track);
        let c = t.and_then(|t| t.clips.get(self.clip?));
        (t.map(|t| t.id.0), c.map(|c| c.id.0))
    }
    /// Follows the same objects after an edit moved, deleted or reordered them.
    pub(crate) fn refocus(&mut self, (track, clip): (Option<u64>, Option<u64>)) {
        let (old, held) = (self.track, self.clip);
        if let Some(i) = self
            .project
            .tracks
            .iter()
            .position(|t| Some(t.id.0) == track)
        {
            self.track = i;
        }
        if let Some(t) = self.project.tracks.get(self.track)
            && clip.is_some()
        {
            self.clip = t.clips.iter().position(|c| Some(c.id.0) == clip);
        }
        if (old, held) != (self.track, self.clip) {
            self.clips_selected.clear();
            self.notes_selected.clear();
            self.note = None;
        }
        self.repair_selection();
    }
    pub(crate) fn repair_selection(&mut self) {
        let len = self.selected().map_or(0, |c| c.notes.len());
        self.notes_selected.retain(|&i| i < len);
        if self.note.is_none_or(|i| !self.notes_selected.contains(&i)) {
            self.notes_selected.clear();
        }
        self.clips_selected.retain(|&(i, j)| {
            self.project
                .tracks
                .get(i)
                .is_some_and(|t| j < t.clips.len())
        });
        if self
            .clip
            .is_none_or(|j| !self.clips_selected.contains(&(self.track, j)))
        {
            self.clips_selected.clear();
        }
        self.track = self.track.min(self.project.tracks.len().saturating_sub(1));
        if self.selected().is_none() {
            // Another clip may be shown in its place, but it is not picked.
            if self.picked == Picked::Clip {
                self.picked = Picked::Nothing;
            }
            self.clip = self
                .project
                .tracks
                .get(self.track)
                .filter(|t| !t.clips.is_empty())
                .map(|_| 0)
        }
        if self
            .note
            .is_some_and(|n| self.selected().is_none_or(|c| n >= c.notes.len()))
        {
            self.note = None
        }
        let tracks = &self.project.tracks;
        self.tracks_selected
            .retain(|id| tracks.iter().any(|t| t.id.0 == *id));
        if !tracks
            .get(self.track)
            .is_some_and(|t| self.tracks_selected.contains(&t.id.0))
        {
            self.tracks_selected.clear();
        }
        let cues = self.project.cues.len();
        self.cues_selected.retain(|&i| i < cues);
        if !self.cues_selected.contains(&self.selected_cue) {
            self.cues_selected.clear();
        }
        self.selected_cue = self
            .selected_cue
            .min(self.project.cues.len().saturating_sub(1));
    }
}
#[test]
fn selecting_a_short_imported_note_never_changes_it_or_records_undo() {
    let ctx = Context::default();
    let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let mut frame = eframe::Frame::_new_kittest();
    studio.project.tracks[0].clips[0].notes[0].duration = 0.005;
    let before = studio.project.clone();
    studio.baseline = Some(before.clone());
    studio.dock = Dock::Editor;
    studio.note = Some(0);
    for _ in 0..3 {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut studio, ctx, &mut frame),
        );
    }
    assert!(studio.project == before);
    assert!(!studio.history.can_undo());
    assert!(!studio.dirty);
}
