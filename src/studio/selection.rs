//! Keep editor selection valid as tracks, clips and notes change.

use super::*;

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
        }
    }
    pub fn select(&mut self, track: usize, clip: Option<usize>) {
        self.ghost.invalidate();
        self.roll_focus = true;
        self.drum_lanes.clear();
        self.track = track.min(self.project.tracks.len().saturating_sub(1));
        self.clip = clip.filter(|&i| {
            self.project
                .tracks
                .get(self.track)
                .is_some_and(|t| i < t.clips.len())
        });
        self.notes_selected.clear();
        self.clips_selected.clear();
        self.tracks_selected.clear();
        self.note = None;
        self.drag = None;
        if let Some(c) = self.selected() {
            let high = c.notes.iter().map(|n| n.pitch).max().unwrap_or(65) as i32;
            self.pitch_top = (high + 2).clamp(13, 127)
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
