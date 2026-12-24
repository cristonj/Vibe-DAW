//! The tempo readout, Tap tempo and the tempo lane.

use super::*;
use crate::model::TempoChange;

fn song() -> Harness {
    let mut h = Harness::new(1440., 1.);
    let mut p = Project::demo();
    p.bpm = 120.;
    p.tempo = vec![TempoChange {
        beat: 32.,
        bpm: 90.,
        ramp: false,
    }]
    .into();
    h.studio.reset(p, None);
    h
}

#[test]
fn the_toolbar_edits_the_tempo_at_the_playhead() {
    let mut h = song();
    h.studio.seek(64.);
    h.tick(vec![]);
    h.click("90.0");
    h.tick(vec![Event::Text("100".into())]);
    h.key(Key::Enter);
    let p = &h.studio.project;
    assert_eq!((p.bpm, p.tempo[0].bpm), (120., 100.));
    h.studio.seek(4.);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    Harness::ink(&out, "120.0");
}

#[test]
fn a_tempo_drag_stays_with_its_point_as_the_song_moves_on() {
    let mut h = song();
    h.studio.seek(31.);
    h.tick(vec![]);
    let at = Harness::ink(&h.tick(vec![]), "120.0").center();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.tick(vec![Event::PointerMoved(at)]);
    h.tick(vec![button(at, true)]);
    h.tick(vec![Event::PointerMoved(at + vec2(20., 0.))]);
    h.studio.beat = 40.;
    h.tick(vec![Event::PointerMoved(at + vec2(40., 0.))]);
    h.tick(vec![button(at + vec2(40., 0.), false)]);
    let p = &h.studio.project;
    assert!(p.bpm > 124., "{}", p.bpm);
    assert_eq!(p.tempo[0].bpm, 90.);
}

#[test]
fn taps_set_the_tempo_at_the_playhead() {
    let mut h = song();
    h.studio.seek(64.);
    h.tick(vec![]);
    for _ in 0..4 {
        h.studio.tap_tempo(&h.ctx.clone(), 64.);
        // Half a second.
        for _ in 0..30 {
            h.tick(vec![]);
        }
    }
    assert_eq!(h.studio.project.bpm, 120.);
    assert_eq!(h.studio.project.tempo[0].bpm, 120.);
}

#[test]
fn the_tempo_lane_takes_typed_values() {
    let mut h = song();
    h.tick(vec![]);
    h.click("Bars 1 – 8");
    h.click("Time selection and song tools");
    h.click("Tempo and key lane");
    h.key(Key::Escape);
    h.key(Key::Escape);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let label = Harness::ink(&out, "90");
    let point = pos2(label.left() - 6., label.center().y + 10.);
    // Long enough that the menu clicks don't count toward a double click.
    for _ in 0..60 {
        h.tick(vec![]);
    }
    for _ in 0..2 {
        h.click_at(point);
    }
    assert!(h.ctx.wants_keyboard_input());
    h.tick(vec![Event::Text("128".into())]);
    h.key(Key::Enter);
    assert_eq!(h.studio.project.tempo[0].bpm, 128.);
    assert_eq!(h.studio.project.tempo.len(), 1);
}
