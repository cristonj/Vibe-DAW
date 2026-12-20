//! Musical and lyric preview behavior at bar boundaries and invalid targets.

use super::*;
use crate::model::Cue;

fn additions(s: Option<Suggestion>) -> Vec<Note> {
    let Some(Suggestion::Add(_, _, notes)) = s else {
        panic!("expected note edits")
    };
    notes
}

#[test]
fn snare_replay_matches_hidden_bar() {
    let mut p = Project::demo();
    p.cues.clear(); // Evaluate straight continuation separately from fills.
    let clip = &mut p.tracks[2].clips[0];
    let expected: Vec<_> = clip
        .notes
        .iter()
        .filter(|n| n.start >= 4. && n.pitch == 38)
        .cloned()
        .collect();
    clip.notes.retain(|n| n.start < 4.);
    let snapshot = p.clone();
    let s = suggest_drum_lane(&p, 2, 0, 4., Some(38));
    assert_eq!(s, suggest_drum_lane(&p, 2, 0, 4., Some(38)));
    assert_eq!(additions(s), expected);
    assert_eq!(snapshot, p);
}

#[test]
fn meter_change_suppresses_copy_then_resumes_in_three_four() {
    let mut p = Project::demo();
    p.set_meter(2, Some(crate::model::Signature::new(3, 4)))
        .unwrap();
    assert!(suggest_drum_steps(&p, 2, 0, 4.).is_none());
    p.tracks[2].clips[0].notes.retain(|n| n.start < 7.);
    let hits = additions(suggest_drum_lane(&p, 2, 0, 7., Some(36)));
    assert_eq!(hits[0].start, 7.);
    assert!(hits.iter().all(|n| n.start + n.duration <= 8.));
}

#[test]
fn fill_and_partial_bar_respect_existing_hits() {
    let mut p = Project::demo();
    let clip = &mut p.tracks[2].clips[0];
    clip.notes.retain(|n| n.start < 4.);
    clip.add(38, 7., 0.25, 0.8);
    let notes = additions(suggest_drum_steps(&p, 2, 0, 6.));
    assert!(
        notes
            .iter()
            .all(|n| n.start >= 6. && n.start + n.duration <= 8. && n.pitch != 38)
    );
    assert!(notes.iter().any(|n| n.start == 7.75));
    p.cues.clear();
    assert!(
        additions(suggest_drum_steps(&p, 2, 0, 6.))
            .iter()
            .all(|n| n.start != 7.75)
    );
}

#[test]
fn bass_and_offset_melody_use_song_bars() {
    let mut p = Project::demo();
    for (t, cursor) in [(1, 4.), (3, 2.)] {
        p.tracks[t].clips[0].notes.retain(|n| n.start < cursor);
        let notes = additions(suggest_notes(&p, t, 0, cursor));
        assert_eq!(notes[0].start, 4.);
        assert!(
            notes
                .iter()
                .all(|n| n.start + n.duration <= p.tracks[t].clips[0].length)
        );
        for n in notes {
            p.tracks[t].clips[0].add(n.pitch, n.start, n.duration, n.velocity)
        }
    }
    p.validate().unwrap();
}

#[test]
fn learns_a_transition_but_rejects_out_of_key_target() {
    let mut p = Project::demo();
    let clip = &mut p.tracks[1].clips[0];
    clip.notes.clear();
    for (i, pitch) in [41, 44, 41].into_iter().enumerate() {
        clip.add(pitch, i as f32, 0.5, 0.7)
    }
    assert_eq!(additions(suggest_notes(&p, 1, 0, 3.))[0].pitch, 44);
    p.tracks[1].clips[0].notes[1].pitch = 42;
    assert!(suggest_notes(&p, 1, 0, 3.).is_none());
}

#[test]
fn minor_voicing_and_collision() {
    let mut p = Project::demo();
    let clip = &mut p.tracks[0].clips[0];
    clip.notes.clear();
    clip.add(60, 0., 1., 0.7);
    clip.add(53, 0., 2., 0.8);
    assert_eq!(
        additions(suggest_notes(&p, 0, 0, 0.)),
        vec![Note::new(56, 0., 1., 0.8)]
    );
    p.tracks[0].clips[0].add(56, 0.5, 1., 0.8);
    assert!(suggest_notes(&p, 0, 0, 0.).is_none());
}

#[test]
fn lyric_prefix_and_rhyme_are_local_and_unicode_safe() {
    let mut p = Project::demo();
    assert!(suggest_lyric(&p, 0).is_none());
    for (start, text) in [
        (9., "future light"),
        (1., "Étoile bright"),
        (2., "Velvet night!"),
        (4., ""),
    ] {
        p.cues.push(Cue {
            id: crate::model::ObjectId::new(),
            start,
            text: text.into(),
            lyric: true,
        });
    }
    assert_eq!(
        suggest_lyric(&p, 7),
        Some(Suggestion::Append(7, "Étoile bright".into()))
    );
    p.cues[7].text = "Étoile ".into();
    assert_eq!(
        suggest_lyric(&p, 7),
        Some(Suggestion::Append(7, "bright".into()))
    );
    p.cues[7].text = "future".into();
    assert!(suggest_lyric(&p, 7).is_none());
}

#[test]
fn invalid_targets_and_empty_context_are_silent() {
    let p = Project::demo();
    for cursor in [-1., 8., f32::NAN] {
        assert!(suggest_drum_steps(&p, 2, 0, cursor).is_none());
        assert!(suggest_notes(&p, 1, 0, cursor).is_none());
    }
    assert!(suggest_notes(&p, 2, 0, 4.).is_none());
    assert!(suggest_notes(&p, 1, 99, 4.).is_none());
    assert!(suggest_drum_steps(&p, 0, 0, 4.).is_none());
    assert!(suggest_drum_steps(&p, 2, 0, 0.).is_none());
    assert!(suggest_lyric(&p, 99).is_none());
}
