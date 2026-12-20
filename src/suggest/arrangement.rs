//! Propose clips and section labels without overwriting existing material.

use super::Suggestion;
use crate::model::{Clip, Cue, MAX_BEATS, Project, Sound};

pub enum LastAction {
    AddedTrack(usize),
    ExtendedSection,
    Boundary,
}

/// Song-relative quarter notes. A section starts at the most recent marker.
pub fn suggest_arrangement(
    p: &Project,
    cursor_beat: f32,
    last_action: LastAction,
) -> Option<Suggestion> {
    if !(0.0..MAX_BEATS).contains(&cursor_beat) {
        return None;
    }
    let bar = p.meter.bar_at(cursor_beat);
    let at = p.meter.bar_start(bar);
    let end = p.meter.bar_end(bar);
    let previous = p
        .cues
        .iter()
        .filter(|q| !q.lyric && q.start < at)
        .max_by(|a, b| a.start.total_cmp(&b.start));
    match last_action {
        LastAction::AddedTrack(t) => {
            let target = p.tracks.get(t)?;
            if !target.clips.is_empty() || target.sound == Sound::Audio {
                return None;
            }
            // Find the busiest bar in the current section, preferring the earliest tie.
            let stop = p
                .cues
                .iter()
                .filter(|q| !q.lyric && q.start > at)
                .map(|q| q.start)
                .min_by(f32::total_cmp)
                .unwrap_or(p.loop_end.max(end));
            let mut best = None;
            let mut count = 0;
            for b in bar..=p.meter.bar_before(stop).min(bar + 15) {
                let start = p.meter.bar_start(b);
                let finish = p.meter.bar_end(b).min(stop);
                let mut active = 0;
                let mut source = None;
                for track in &p.tracks {
                    if track.mute || track.sound == Sound::Audio {
                        continue;
                    }
                    if let Some(clip) = track
                        .clips
                        .iter()
                        .find(|c| !c.muted && c.start < finish && c.end() > start)
                    {
                        active += 1;
                        if (track.sound == Sound::Drums) == (target.sound == Sound::Drums)
                            && (source.is_none() || track.sound == target.sound)
                        {
                            source = Some(clip);
                        }
                    }
                }
                if active <= count {
                    continue;
                }
                if let Some(src) = source {
                    let mut clip = Clip::new("Answer", start, finish - start);
                    for n in src.notes.iter() {
                        let offset = src.start + n.start - start;
                        if (0.0..clip.length).contains(&offset)
                            && clip.length - offset >= crate::model::MIN_NOTE_BEATS
                        {
                            clip.add(
                                n.pitch,
                                offset,
                                n.duration.min(clip.length - offset),
                                n.velocity * 0.8,
                            );
                        }
                    }
                    if !clip.notes.is_empty() {
                        best = Some(clip);
                        count = active
                    }
                }
            }
            Some(Suggestion::Clips(vec![(t, best?)]))
        }
        LastAction::Boundary => {
            if at != cursor_beat
                || p.cues.len() >= 4096
                || p.cues.iter().any(|q| !q.lyric && q.start == at)
            {
                return None;
            }
            let label = match previous?.text.trim().to_lowercase().as_str() {
                "intro" | "hook" | "chorus" => "Verse",
                "verse" | "break" | "bridge" => {
                    if p.cues
                        .iter()
                        .any(|q| q.start < at && q.text == "Hook" && !q.lyric)
                    {
                        "Hook"
                    } else {
                        "Chorus"
                    }
                }
                _ => return None,
            };
            Some(Suggestion::Label(Cue {
                id: crate::model::ObjectId::new(),
                start: at,
                text: label.into(),
                lyric: false,
            }))
        }
        LastAction::ExtendedSection => {
            if at != cursor_beat {
                return None;
            }
            let from = previous?.start;
            let limit = p
                .cues
                .iter()
                .filter(|q| !q.lyric && q.start > at)
                .map(|q| q.start)
                .fold((at + at - from).min(MAX_BEATS), f32::min);
            let mut clips = Vec::new();
            for (i, track) in p.tracks.iter().enumerate() {
                if track.mute || track.sound == Sound::Audio {
                    continue;
                }
                for src in track
                    .clips
                    .iter()
                    .filter(|c| !c.muted && c.start >= from && c.end() <= at && !c.notes.is_empty())
                {
                    let mut clip = src.clone();
                    clip.id = crate::model::ObjectId::new();
                    clip.start = at + (src.start - from);
                    if clip.end() > limit
                        || track
                            .clips
                            .iter()
                            .any(|c| c.start < clip.end() && c.end() > clip.start)
                    {
                        continue;
                    }
                    if track.sound == Sound::Drums && clip.end() == limit && clip.length >= 0.25 {
                        let pickup = clip.length - 0.25;
                        if let Some(hit) = clip.notes.iter().find(|n| {
                            !clip
                                .notes
                                .iter()
                                .any(|a| a.pitch == n.pitch && a.start + a.duration > pickup)
                        }) {
                            clip.add(hit.pitch, pickup, 0.2, hit.velocity * 0.6);
                        }
                    }
                    clips.push((i, clip));
                }
            }
            // Leave space before the return when another layer carries the section.
            if clips.iter().any(|(i, _)| p.tracks[*i].sound != Sound::Pad)
                || p.tracks.iter().any(|t| {
                    !t.mute
                        && t.sound != Sound::Pad
                        && t.clips
                            .iter()
                            .any(|c| !c.muted && c.start < limit && c.end() > at)
                })
            {
                clips.retain(|(i, _)| p.tracks[*i].sound != Sound::Pad);
            }
            (!clips.is_empty()).then_some(Suggestion::Clips(clips))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;
    #[test]
    fn first_clip_is_aligned_and_only_for_empty_tracks() {
        let mut p = Project::demo();
        p.tracks.push(Track::new("Extra", Sound::Drums));
        let Some(Suggestion::Clips(mut clips)) =
            suggest_arrangement(&p, 1., LastAction::AddedTrack(5))
        else {
            panic!()
        };
        let (i, clip) = clips.pop().unwrap();
        assert_eq!((i, clip.start, clip.length), (5, 0., 4.));
        assert!(clip.notes.iter().any(|n| n.pitch == 36));
        p.tracks[i].clips.push(clip);
        p.validate().unwrap();
        assert!(suggest_arrangement(&p, 1., LastAction::AddedTrack(5)).is_none());
    }

    #[test]
    fn return_drops_pad_and_adds_pickup_without_overwriting() {
        let mut p = Project::demo();
        let Some(Suggestion::Clips(clips)) =
            suggest_arrangement(&p, 32., LastAction::ExtendedSection)
        else {
            panic!()
        };
        assert!(
            clips
                .iter()
                .all(|(i, c)| *i != 4 && c.start >= 32. && c.end() <= 40.)
        );
        assert!(
            clips
                .iter()
                .any(|(i, c)| *i == 2 && c.notes.iter().any(|n| n.start == 7.75 && n.pitch == 36))
        );
        for (i, c) in clips {
            p.tracks[i].clips.push(c)
        }
        p.validate().unwrap();
        assert!(suggest_arrangement(&p, 32., LastAction::ExtendedSection).is_none());
    }

    #[test]
    fn labels_only_at_unmarked_boundaries() {
        let p = Project::demo();
        assert_eq!(
            suggest_arrangement(&p, 32., LastAction::Boundary),
            Some(Suggestion::Label(Cue {
                id: crate::model::ObjectId::new(),
                start: 32.,
                text: "Verse".into(),
                lyric: false
            }))
        );
        for beat in [24., 32.5, -1., MAX_BEATS] {
            assert!(suggest_arrangement(&p, beat, LastAction::Boundary).is_none())
        }
    }
}
