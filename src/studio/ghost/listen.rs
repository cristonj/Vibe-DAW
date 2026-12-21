//! Audition the same edit Tab would commit, without touching the saved song.
use super::*;

pub(super) fn mix(source: &Project, idea: &Suggestion) -> Option<(Project, f32, f32)> {
    let mut first = MAX_BEATS;
    let mut last = 0_f32;
    let mut include = |start: f32, end: f32| {
        first = first.min(start);
        last = last.max(end);
    };
    if let Some(add) = &idea.notes {
        let offset = source.tracks.get(add.track)?.clips.get(add.clip)?.start;
        for note in &add.notes {
            include(offset + note.start, offset + note.start + note.duration);
        }
    }
    for (_, clip) in &idea.clips {
        include(clip.start, clip.end());
    }
    if !idea.text.is_empty() || idea.cues.iter().any(|c| c.lyric) {
        for cue in idea
            .text
            .iter()
            .filter_map(|(i, _)| source.cues.get(*i))
            .chain(&idea.cues)
        {
            include(
                cue.start,
                cue.end()
                    .unwrap_or_else(|| source.meter.bar_end(source.meter.bar_at(cue.start))),
            );
        }
    }
    if last <= first {
        return None;
    }
    let mut song = source.clone();
    apply::accept(&mut song, &mut idea.clone(), false);
    crate::edit::sync_links(source, &mut song);
    song.repeat = false;
    song.validate().ok()?;
    // A beat of context for pickups, then let the last chord ring through the bar.
    let end = song
        .meter
        .bar_end(song.meter.bar_before(last))
        .min(MAX_BEATS);
    Some((song, (first - 1.).max(0.), end))
}

impl Studio {
    pub(in crate::studio) fn stop_idea(&mut self) -> bool {
        if self.ghost.listen_origin.is_none() {
            return false;
        }
        self.stop();
        true
    }

    pub(super) fn toggle_idea(&mut self) {
        if self.stop_idea() || self.recording.open {
            return;
        }
        let Some(v) = &self.ghost.preview else { return };
        if v.project != self.project {
            return;
        }
        let Some((song, start, end)) = self.ghost.idea().and_then(|s| mix(&self.project, s)) else {
            self.status = "No playable suggestion here".into();
            return;
        };
        if self.section.is_some() {
            self.stop();
        }
        self.open_player();
        let Some(player) = &self.player else { return };
        self.ghost.listen_origin = Some(self.beat);
        self.producer.audition_end = None;
        self.auditioning = false;
        self.scrubbing = None;
        self.beat = start;
        self.playing = true;
        player.start_song(song, start, true, Some(end));
    }
}
