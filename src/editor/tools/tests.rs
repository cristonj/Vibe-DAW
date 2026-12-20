//! Regression tests for MIDI transformations and tap tempo.

use super::*;

fn run(notes: &[Note], edit: Edit) -> Vec<Note> {
    let mut c = Clip::new("Test", 0., 8.);
    c.notes = notes.to_vec().into();
    apply(
        &c,
        &(0..notes.len()).collect::<Vec<_>>(),
        &MeterMap::default(),
        edit,
    )
    .unwrap()
}

fn chord() -> [Note; 3] {
    [64, 60, 67].map(|p| Note::new(p, 0., 1.25, 0.5))
}

#[test]
fn quantize_strength_respects_selection() {
    let mut c = Clip::new("Test", 0., 4.);
    c.notes = vec![Note::new(60, 0.375, 1., 1.); 2].into();
    let result = apply(
        &c,
        &[1, 1],
        &MeterMap::default(),
        Edit::Quantize {
            grid: 0.5,
            percent: 50,
        },
    )
    .unwrap();
    assert_eq!(result[0], c.notes[0]);
    assert_eq!(result[1].start, 0.4375);
}

#[test]
fn humanize_is_seeded_and_bounded() {
    let edit = |seed| Edit::Humanize {
        beats: 0.1,
        velocity: 0.2,
        seed,
    };
    let a = run(&chord(), edit(10));
    assert_eq!(a, run(&chord(), edit(10)));
    assert_ne!(a, run(&chord(), edit(11)));
    assert!(
        a.iter()
            .all(|n| (0.0..=0.1).contains(&n.start) && (0.3..=0.7).contains(&n.velocity))
    );
}

#[test]
fn strum_orders_by_pitch() {
    for (spacing, expected) in [(0.125, [0.125, 0., 0.25]), (-0.125, [0.125, 0.25, 0.])] {
        assert_eq!(
            run(&chord(), Edit::Strum { spacing })
                .iter()
                .map(|n| n.start)
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn arp_directions_and_rate() {
    for (direction, pitches) in [
        (Direction::Up, [60, 64, 67, 60, 64]),
        (Direction::Down, [67, 64, 60, 67, 64]),
        (Direction::UpDown, [60, 64, 67, 64, 60]),
    ] {
        let a = run(
            &chord(),
            Edit::Arpeggiate {
                direction,
                rate: 0.25,
            },
        );
        assert_eq!(a.iter().map(|n| n.pitch).collect::<Vec<_>>(), pitches);
        assert_eq!(a[4].start, 1.);
        assert_eq!(a[4].duration, 0.25);
    }
}

#[test]
fn chop_and_glue_round_trip() {
    let original = chord()[0];
    let parts = run(&[original], Edit::Chop(5));
    assert_eq!(parts.len(), 5);
    assert_eq!(parts[3].start, 0.75);
    assert_eq!(run(&parts, Edit::Glue), [original]);
    assert_eq!(run(&parts[..1], Edit::Glue), parts[..1]);
    assert_eq!(run(&chord(), Edit::Glue).len(), 3);
}

#[test]
fn flip_uses_note_ends_and_pitch_extremes() {
    let notes = [Note::new(60, 1., 1., 1.), Note::new(72, 3., 0.5, 1.)];
    let reversed = run(&notes, Edit::Reverse);
    assert_eq!(reversed[0].start, 2.5);
    assert_eq!(reversed[1].start, 1.);
    assert_eq!(run(&reversed, Edit::Reverse), notes);
    assert_eq!(run(&chord(), Edit::Invert)[0].pitch, 63);
}

#[test]
fn minor_scale_and_ties_snap_down() {
    let mask = scale("F minor").unwrap();
    assert_eq!(mask, scale("Fm").unwrap());
    assert_eq!(scale("Db major"), scale("C# major"));
    assert!(mask[5] && mask[8] && !mask[9]);
    assert_eq!(
        run(&[Note::new(69, 0., 1., 1.)], Edit::Snap(mask))[0].pitch,
        68
    );
    assert!(scale("unknown").is_none());
}

#[test]
fn tap_averages_and_resets() {
    let mut taps = Taps::default();
    assert_eq!(taps.tap(0.), None);
    assert_eq!(taps.tap(0.5), Some(120.));
    assert_eq!(taps.tap(1.5), Some(80.));
    assert_eq!(taps.tap(4.), None);
}

#[test]
fn reject_invalid_indices_and_unplayable_steps() {
    let mut clip = Clip::new("Short", 0., 1.);
    clip.notes.push(Note::new(60, 0.9995, MIN_NOTE_BEATS, 1.));
    let meter = MeterMap::default();
    assert!(apply(&clip, &[1], &meter, Edit::Reverse).is_err());
    assert!(apply(&clip, &[0], &meter, Edit::Chop(2)).is_err());
    assert!(
        apply(
            &clip,
            &[0],
            &meter,
            Edit::Arpeggiate {
                direction: Direction::Up,
                rate: 0.25,
            }
        )
        .is_err()
    );
    assert_eq!(
        apply(&clip, &[], &meter, Edit::Glue).unwrap(),
        clip.notes.to_vec()
    );
}
