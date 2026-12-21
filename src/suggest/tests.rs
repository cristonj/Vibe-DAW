//! Musical previews on real patterns, bar boundaries and invalid targets.
use super::*;
use crate::model::Signature;

fn added(s: &Suggestion) -> &[Note] {
    &s.notes.as_ref().expect("note suggestion").notes
}
fn accept(p: &mut Project, s: &Suggestion) {
    let n = s.notes.as_ref().unwrap();
    let c = &mut p.tracks[n.track].clips[n.clip];
    c.notes.extend(&n.notes);
    c.length = n.length;
    p.validate().unwrap();
}
/// One track with a single clip of the given bars.
fn solo(sound: Sound, bars: f32, notes: &[(u8, f32, f32)]) -> Project {
    let mut p = Project {
        key: "F minor".into(),
        ..Default::default()
    };
    let mut t = Track::new("Part", sound);
    let mut c = Clip::new("Idea", 0., bars * 4.);
    for &(pitch, start, length) in notes {
        c.add(pitch, start, length, 0.8);
    }
    t.clips.push(c);
    p.tracks.push(t);
    p
}

#[test]
fn two_bars_of_chords_become_an_eight_bar_progression() {
    let mut notes = vec![];
    for (b, chord) in [[53, 56, 60], [49, 53, 56]].iter().enumerate() {
        for &pitch in chord {
            notes.push((pitch, b as f32 * 4., 1.4));
            notes.push((pitch, b as f32 * 4. + 1.5, 2.4));
        }
    }
    let mut p = solo(Sound::Keys, 8., &notes);
    let ideas = super::notes(&p, 0, 0, 5.5, Some(56));
    let first = &ideas[0];
    assert_eq!(first.title, "Ab Eb Fm Db …");
    assert_eq!(first.bars(&p), 6);
    let bar = |i: usize| -> Vec<u8> {
        added(first)
            .iter()
            .filter(|n| n.start == i as f32 * 4.)
            .map(|n| n.pitch % 12)
            .collect()
    };
    assert_eq!(bar(2).len(), 3);
    assert!(bar(2).iter().all(|p| [8, 0, 3].contains(p)));
    assert!(bar(3).iter().all(|p| [3, 7, 10].contains(p)));
    // The rhythm the player set up holds in every new bar.
    for b in 2..8 {
        assert!(added(first).iter().any(|n| n.start == b as f32 * 4. + 1.5));
    }
    // Alternatives take the harmony somewhere else.
    assert!(
        ideas.len() >= 3,
        "{:?}",
        ideas.iter().map(|s| &s.title).collect::<Vec<_>>()
    );
    assert!(ideas[1].title != first.title);
    let written = p.tracks[0].clips[0].notes.clone();
    accept(&mut p, first);
    assert_eq!(p.tracks[0].clips[0].notes[..written.len()], written[..]);
}

#[test]
fn a_melody_follows_chords_already_written_on_another_track() {
    let mut p = solo(
        Sound::Lead,
        4.,
        &[(72, 0., 0.5), (75, 0.5, 0.5), (77, 1.5, 1.), (75, 3., 1.)],
    );
    let mut keys = Track::new("Keys", Sound::Keys);
    let mut c = Clip::new("Chords", 0., 16.);
    for (b, chord) in [[53, 56, 60], [49, 53, 56], [51, 55, 58], [48, 51, 55]]
        .iter()
        .enumerate()
    {
        for &pitch in chord {
            c.add(pitch, b as f32 * 4., 4., 0.7);
        }
    }
    keys.clips.push(c);
    p.tracks.push(keys);
    let ideas = super::notes(&p, 0, 0, 3., Some(75));
    assert_eq!(ideas[0].bars(&p), 3);
    // Bar two moves with the Db chord instead of repeating Fm.
    let second: Vec<_> = added(&ideas[0])
        .iter()
        .filter(|n| n.start < 8.)
        .map(|n| n.pitch % 12)
        .collect();
    assert_eq!(second[0], 8);
    // The phrase lands on a held chord tone of the last bar.
    let last = added(&ideas[0]).last().unwrap();
    assert!([0, 3, 7].contains(&(last.pitch % 12)));
    assert!(last.start + last.duration <= 16.);
    assert!(ideas.iter().any(|s| s.title == "Answer"));
    for s in &ideas {
        assert!(
            added(s)
                .windows(2)
                .all(|w| w[0].start + w[0].duration <= w[1].start + 1e-3)
        );
    }
}

#[test]
fn a_full_two_bar_idea_grows_to_four_and_stops_at_the_next_clip() {
    let mut p = solo(
        Sound::Bass,
        2.,
        &[(41, 0., 1.), (41, 2.5, 1.), (37, 4., 1.), (37, 6.5, 1.)],
    );
    let s = super::notes(&p, 0, 0, 6.5, Some(37)).remove(0);
    assert_eq!(s.notes.as_ref().unwrap().length, 16.);
    let next = Clip::new("Next", 12., 4.);
    p.tracks[0].clips.push(next);
    let s = super::notes(&p, 0, 0, 6.5, Some(37)).remove(0);
    assert_eq!(s.notes.as_ref().unwrap().length, 12.);
    p.tracks[0].clips[0].link = Some(crate::model::HexId(7));
    assert!(
        super::notes(&p, 0, 0, 6.5, Some(37))
            .iter()
            .all(|s| s.notes.as_ref().unwrap().length == 8.)
    );
}

#[test]
fn drums_finish_the_bar_then_four_bars_with_a_fill() {
    // Hats and a kick started in an empty four-bar clip.
    let mut p = solo(
        Sound::Drums,
        4.,
        &[
            (36, 0., 0.25),
            (38, 1., 0.25),
            (42, 0., 0.2),
            (42, 0.5, 0.2),
        ],
    );
    let ideas = super::notes(&p, 0, 0, 0.5, Some(42));
    let first = &ideas[0];
    assert_eq!(first.title, "Groove + fill");
    assert_eq!(first.bars(&p), 4);
    let on = |s: &Suggestion, pitch, b| added(s).iter().any(|n| n.pitch == pitch && n.start == b);
    assert!(
        [1., 1.5, 2., 2.5, 3., 3.5]
            .iter()
            .all(|&b| on(first, 42, b))
    );
    assert!(on(first, 38, 5.) && on(first, 36, 8.));
    // The last beat rolls on the snare and gets louder.
    let roll: Vec<_> = added(first)
        .iter()
        .filter(|n| n.pitch == 38 && n.start >= 15.)
        .collect();
    assert_eq!(roll.len(), 4);
    assert!(roll.windows(2).all(|w| w[0].velocity < w[1].velocity));
    let plain = ideas.iter().find(|s| s.title == "Groove").unwrap();
    assert!(!on(plain, 38, 15.25));
    accept(&mut p, first);
}

#[test]
fn existing_hits_and_lanes_stay_exactly_as_written() {
    let mut p = Project::demo();
    p.cues.clear();
    let clip = &mut p.tracks[2].clips[0];
    clip.notes.retain(|n| n.start < 4. || n.pitch == 42);
    let written = clip.notes.clone();
    // One new kick in a bar whose hats are already there: only kicks follow.
    clip.add(36, 4., 0.25, 0.9);
    let s = super::notes(&p, 2, 0, 4., Some(36)).remove(0);
    assert!(
        added(&s)
            .iter()
            .filter(|n| n.start < 8.)
            .all(|n| n.pitch == 36 && n.start > 4.)
    );
    accept(&mut p, &s);
    let now = &p.tracks[2].clips[0].notes;
    assert!(written.iter().all(|n| now.contains(n)));
}

#[test]
fn one_edit_can_repeat_in_every_matching_bar() {
    let mut hits = vec![];
    for b in 0..4 {
        for (pitch, at) in [(36, 0.), (38, 1.), (36, 2.), (38, 3.)] {
            hits.push((pitch, b as f32 * 4. + at, 0.25));
        }
    }
    hits.push((36, 1.75, 0.25));
    let p = solo(Sound::Drums, 4., &hits);
    let s = super::notes(&p, 0, 0, 1.75, Some(36))
        .into_iter()
        .find(|s| s.title == "Match 3 other bars")
        .unwrap();
    let starts: Vec<_> = added(&s).iter().map(|n| n.start).collect();
    assert_eq!(starts, [5.75, 9.75, 13.75]);
}

#[test]
fn a_new_part_listens_to_the_song() {
    let mut p = Project::demo();
    for sound in [
        Sound::Bass,
        Sound::Pad,
        Sound::Keys,
        Sound::Pluck,
        Sound::Bell,
        Sound::Drums,
    ] {
        let mut t = Track::new("New", sound);
        t.clips.push(Clip::new("Pattern", 16., 4.));
        p.tracks.push(t);
        let i = p.tracks.len() - 1;
        let ideas = super::notes(&p, i, 0, 0., None);
        assert!(!ideas.is_empty(), "{sound:?}");
        assert_eq!(ideas[0].bars(&p), 4, "{sound:?}");
        for s in &ideas {
            accept(&mut p.clone(), s);
        }
        if sound == Sound::Bass {
            // Bars 5 to 8 are Eb, Eb, Cm, Cm.
            let roots: Vec<_> = [0., 8.]
                .iter()
                .map(|b| {
                    added(&ideas[0])
                        .iter()
                        .find(|n| n.start == *b)
                        .unwrap()
                        .pitch
                        % 12
                })
                .collect();
            assert_eq!(roots, [3, 0]);
        }
        p.tracks.pop();
    }
    // With nothing to listen to there is nothing to say.
    for sound in [Sound::Bass, Sound::Drums] {
        assert!(super::notes(&solo(sound, 4., &[]), 0, 0, 0., None).is_empty());
    }
}

#[test]
fn odd_meters_keep_their_bar_lines() {
    let mut p = solo(
        Sound::Drums,
        1.,
        &[(36, 0., 0.25), (38, 2., 0.25), (42, 1., 0.2)],
    );
    p.set_meter(1, Some(Signature::new(3, 4))).unwrap();
    p.tracks[0].clips[0].length = 3.;
    let s = super::notes(&p, 0, 0, 2., Some(38)).pop().unwrap();
    accept(&mut p, &s);
    let c = &p.tracks[0].clips[0];
    assert_eq!(c.length, 12.);
    // A bar in a new meter is never filled from the old one.
    p.set_meter(3, Some(Signature::new(7, 8))).unwrap();
    p.tracks[0].clips[0].length = 3.;
    p.tracks[0].clips[0].notes.retain(|n| n.start < 3.);
    for s in super::notes(&p, 0, 0, 2., Some(38)) {
        assert!(s.notes.unwrap().length <= 6.);
    }
}

#[test]
fn minor_voicing_and_collision() {
    let mut p = solo(Sound::Keys, 2., &[(60, 0., 1.), (53, 0., 2.)]);
    let ideas = super::notes(&p, 0, 0, 0., Some(53));
    assert_eq!(ideas[0].title, "Complete Fm");
    assert_eq!(added(&ideas[0]), [Note::new(56, 0., 1., 0.8)]);
    p.tracks[0].clips[0].add(56, 0.5, 1., 0.8);
    assert!(
        super::notes(&p, 0, 0, 0., Some(53))
            .iter()
            .all(|s| !s.title.starts_with("Complete"))
    );
}

#[test]
fn every_position_is_deterministic_valid_and_additive() {
    let mut p = Project::demo();
    p.set_meter(5, Some(Signature::new(5, 4))).unwrap();
    for t in 0..p.tracks.len() {
        for c in 0..p.tracks[t].clips.len() {
            for step in 0..=32 {
                let cursor = step as f32 * 0.25;
                let ideas = super::notes(&p, t, c, cursor, None);
                assert_eq!(ideas, super::notes(&p, t, c, cursor, None));
                assert!(ideas.len() <= MAX_IDEAS);
                for s in &ideas {
                    let mut next = p.clone();
                    accept(&mut next, s);
                    let (old, new) = (&p.tracks[t].clips[c], &next.tracks[t].clips[c]);
                    assert_eq!(old.notes[..], new.notes[..old.notes.len()]);
                    assert!(
                        next.tracks[t].clips.iter().enumerate().all(|(i, x)| {
                            i == c || x.start >= new.end() || x.end() <= new.start
                        })
                    );
                }
            }
        }
    }
    for cursor in [-1., 99., f32::NAN] {
        assert!(super::notes(&p, 2, 0, cursor, None).is_empty());
    }
    assert!(super::notes(&p, 1, 99, 4., None).is_empty());
    assert!(super::notes(&p, 99, 0, 4., None).is_empty());
}

#[test]
fn a_long_song_is_still_quick() {
    let mut p = Project::demo();
    for t in &mut p.tracks {
        let clips = t.clips.clone();
        for k in 1..24 {
            for c in &clips {
                let mut c = c.clone();
                c.start += k as f32 * 32.;
                t.clips.push(c);
            }
        }
    }
    let last = p.tracks[0].clips.len() - 1;
    let start = std::time::Instant::now();
    assert!(!super::notes(&p, 0, last, 7., None).is_empty());
    assert!(!sections(&p, p.beats(), None, None).is_empty());
    let took = start.elapsed();
    // An unoptimized build on a busy machine still answers well inside a beat.
    assert!(took.as_millis() < 400, "{took:?}");
}

#[test]
fn chords_over_a_written_progression_still_get_alternatives() {
    let mut p = solo(Sound::Pad, 8., &[]);
    let mut bass = Track::new("Bass", Sound::Bass);
    let mut line = Clip::new("Roots", 0., 32.);
    for (b, root) in [41, 37, 44, 39, 41, 37, 34, 36].into_iter().enumerate() {
        line.add(root, b as f32 * 4., 4., 0.8);
    }
    bass.clips.push(line);
    p.tracks.push(bass);
    for (b, chord) in [[53, 56, 60], [53, 56, 61]].iter().enumerate() {
        for &pitch in chord {
            p.tracks[0].clips[0].add(pitch, b as f32 * 4., 4., 0.7);
        }
    }
    let ideas = notes(&p, 0, 0, 8., None);
    let named = |t: &str| ideas.iter().find(|s| s.title == t).unwrap();
    let low = |s: &Suggestion, bar: f32| {
        let at = |n: &&Note| n.start >= bar * 4. && n.start < bar * 4. + 4.;
        added(s).iter().filter(at).map(|n| n.pitch).min().unwrap()
    };
    let rise = named("Rising voicings");
    assert!(low(rise, 7.) > low(rise, 2.));
    // Eight single notes in each bar, in the same six bars.
    let broken = named("Broken chords");
    assert_eq!(added(broken).len(), 48);
    assert!(
        added(broken)
            .windows(2)
            .all(|w| w[1].start - w[0].start > 0.4)
    );
}
