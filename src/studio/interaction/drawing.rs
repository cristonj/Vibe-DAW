//! The pen, the brush, the eraser and chords in the piano roll.

use super::*;
use crate::editor::{
    Snap,
    draw::{Pen, Stamp},
};

/// An empty clip in C major on an eighth-note grid.
struct Roll {
    h: Harness,
    /// Where beat zero and C4 are, and the size of a beat and a row.
    zero: Pos2,
    scale: Vec2,
}
impl Roll {
    fn new(pen: Pen) -> Self {
        let mut h = Harness::piano_roll([60, 58, 56]);
        h.studio.project.key = "C major".into();
        h.studio.project.keys.clear();
        h.studio.selected_mut().unwrap().notes.clear();
        h.studio.snap = 0.5.into();
        h.studio.length = 0.5;
        h.studio.pen = pen;
        (h.studio.pitch_top, h.studio.roll_focus) = (67, true);
        for _ in 0..3 {
            h.tick(vec![]);
        }
        let out = h.tick(vec![]);
        let (c, b) = (Harness::ink(&out, "C4"), Harness::ink(&out, "B3"));
        let bars = ["1.1", "2.1"].map(|bar| Harness::ink(&out, bar).left());
        let scale = vec2((bars[1] - bars[0]) / 4., b.center().y - c.center().y);
        let zero = pos2(c.left() + 47., c.center().y);
        h.studio.history.finish();
        Self { h, zero, scale }
    }
    fn at(&self, beat: f32, pitch: i32) -> Pos2 {
        self.zero + vec2(beat, (60 - pitch) as f32) * self.scale
    }
    fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) {
        self.h.tick(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            },
        ]);
    }
    fn stroke(&mut self, button: PointerButton, modifiers: Modifiers, points: &[(f32, i32)]) {
        let points: Vec<_> = points.iter().map(|&(b, p)| self.at(b, p)).collect();
        self.h.tick(vec![Event::PointerMoved(points[0])]);
        self.button(points[0], button, true, modifiers);
        for &p in &points[1..] {
            // The held keys come with every frame.
            let key = Event::Key {
                key: Key::F20,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            self.h.tick(vec![Event::PointerMoved(p), key]);
        }
        self.button(*points.last().unwrap(), button, false, modifiers);
        self.h.tick(vec![]);
    }
    fn draw(&mut self, points: &[(f32, i32)]) {
        self.stroke(PointerButton::Primary, Modifiers::NONE, points);
    }
    fn notes(&self) -> Vec<(f32, u8, f32)> {
        let notes = &self.h.studio.selected().unwrap().notes;
        let round = |v: f32| (v * 1000.).round() / 1000.;
        let mut all: Vec<_> = (notes.iter())
            .map(|n| (round(n.start), n.pitch, round(n.duration)))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        all
    }
    fn undo(&mut self) {
        self.h.studio.perform(Action::Undo).unwrap();
    }
}

#[test]
fn the_pen_writes_on_press_and_keeps_the_last_length() {
    let mut r = Roll::new(Pen::Draw);
    let at = r.at(1.1, 60);
    r.button(at, PointerButton::Primary, true, Modifiers::NONE);
    assert_eq!(r.notes(), [(1., 60, 0.5)]);
    r.button(at, PointerButton::Primary, false, Modifiers::NONE);
    assert_eq!(r.notes().len(), 1);
    // Sideways sets the length, and the next note is as long.
    r.draw(&[(2.1, 62), (2.6, 62), (3.4, 62)]);
    assert_eq!(r.notes()[1], (2., 62, 1.5));
    r.draw(&[(4.2, 64)]);
    assert_eq!(r.notes()[2], (4., 64, 1.5));
    // Up and down corrects the pitch without touching the length.
    r.draw(&[(6.2, 60), (6.2, 62), (6.25, 65)]);
    assert_eq!(r.notes()[3], (6., 65, 1.5));
    r.undo();
    assert_eq!(r.notes().len(), 3);
    // Back past the start reaches for an earlier beat.
    r.draw(&[(7.2, 62), (6.4, 62), (5.6, 62)]);
    assert_eq!(r.notes()[3], (5.5, 62, 2.));
}

#[test]
fn a_changed_note_sets_the_next_one() {
    let mut r = Roll::new(Pen::Select);
    r.draw(&[(1.1, 60)]);
    assert_eq!(r.notes(), [(1., 60, 0.5)]);
    let c = r.h.studio.selected_mut().unwrap();
    (c.notes[0].duration, c.notes[0].velocity) = (2., 0.4);
    r.h.tick(vec![]);
    r.draw(&[(4.1, 62)]);
    assert_eq!(r.notes()[1], (4., 62, 2.));
    assert_eq!(r.h.studio.selected().unwrap().notes[1].velocity, 0.4);
}

#[test]
fn the_brush_follows_the_pointer_in_one_undo_step() {
    let mut r = Roll::new(Pen::Paint);
    r.draw(&[(0.1, 60), (1.9, 60)]);
    let four = [0., 0.5, 1., 1.5].map(|b| (b, 60, 0.5));
    assert_eq!(r.notes(), four);
    // Over the same notes again nothing doubles.
    r.draw(&[(2.1, 60), (0.1, 60)]);
    assert_eq!(r.notes().len(), 5);
    r.undo();
    assert_eq!(r.notes(), four);
    r.undo();
    assert_eq!(r.notes(), []);
    // A line across the rows is a melody, and Shift would hold it level.
    r.h.studio.in_key = true;
    r.draw(&[(0.2, 60), (0.7, 61), (1.2, 63), (1.7, 64)]);
    let pitches: Vec<_> = r.notes().iter().map(|n| n.1).collect();
    assert_eq!(pitches, [60, 62, 62, 64]);
}

#[test]
fn chords_land_in_the_key_and_escape_takes_them_back() {
    let mut r = Roll::new(Pen::Draw);
    r.h.studio.stamp = Stamp::InKey(3);
    r.draw(&[(1.1, 62)]);
    let pitches = |r: &Roll| r.notes().iter().map(|n| n.1).collect::<Vec<_>>();
    assert_eq!(pitches(&r), [62, 65, 69]);
    assert_eq!(r.h.studio.notes_selected.len(), 3);
    // In key, the arrows move the chord by steps of the scale.
    r.h.studio.in_key = true;
    r.h.key(Key::ArrowUp);
    assert_eq!(pitches(&r), [64, 67, 71]);
    r.h.key(Key::ArrowDown);
    assert_eq!(pitches(&r), [62, 65, 69]);
    let at = r.at(4.1, 60);
    r.button(at, PointerButton::Primary, true, Modifiers::NONE);
    assert_eq!(r.notes().len(), 6);
    r.h.key(Key::Escape);
    assert_eq!(r.notes().len(), 3);
    r.button(at, PointerButton::Primary, false, Modifiers::NONE);
    assert_eq!(r.notes().len(), 3);
}

#[test]
fn the_right_button_erases_what_it_crosses() {
    let mut r = Roll::new(Pen::Select);
    let c = r.h.studio.selected_mut().unwrap();
    for (pitch, start) in [(60, 1.), (60, 2.), (60, 3.), (62, 2.)] {
        c.add(pitch, start, 0.5, 0.8);
    }
    r.h.tick(vec![]);
    r.h.studio.history.finish();
    r.stroke(
        PointerButton::Secondary,
        Modifiers::NONE,
        &[(0.8, 60), (1.6, 60), (2.2, 60)],
    );
    assert_eq!(r.notes(), [(2., 62, 0.5), (3., 60, 0.5)]);
    r.undo();
    assert_eq!(r.notes().len(), 4);
    // Without a drag it opens the menu, unless a setting says otherwise.
    r.stroke(PointerButton::Secondary, Modifiers::NONE, &[(3.2, 60)]);
    assert_eq!(r.notes().len(), 4);
    r.h.click("Delete");
    assert_eq!(r.notes().len(), 3);
    r.h.studio.right_erases = true;
    r.stroke(PointerButton::Secondary, Modifiers::NONE, &[(2.2, 62)]);
    assert_eq!(r.notes().len(), 2);
    r.h.studio.pen = Pen::Erase;
    r.draw(&[(0.6, 60), (2.4, 60)]);
    assert_eq!(r.notes(), []);
}

#[test]
fn the_eraser_never_writes_and_escape_restores_the_next_length() {
    let mut r = Roll::new(Pen::Erase);
    r.draw(&[(1.1, 60)]);
    assert_eq!(r.notes(), []);
    r.h.studio.pen = Pen::Draw;
    let points = [1.1, 1.8, 3.4].map(|beat| r.at(beat, 60));
    r.button(points[0], PointerButton::Primary, true, Modifiers::NONE);
    for p in &points[1..] {
        r.h.tick(vec![Event::PointerMoved(*p)]);
    }
    assert!(r.h.studio.length > 0.5);
    r.h.key(Key::Escape);
    r.button(points[2], PointerButton::Primary, false, Modifiers::NONE);
    assert_eq!(r.notes(), []);
    assert_eq!(r.h.studio.length, 0.5);
}

#[test]
fn one_note_gets_louder_by_hand_and_alt_at_its_edge_makes_no_copy() {
    let mut r = Roll::new(Pen::Select);
    r.h.studio.selected_mut().unwrap().add(60, 1., 1., 0.4);
    r.h.tick(vec![]);
    r.stroke(
        PointerButton::Primary,
        Modifiers::CTRL | Modifiers::SHIFT,
        &[(1.5, 60), (1.5, 62), (1.5, 64)],
    );
    let note = r.h.studio.selected().unwrap().notes[0];
    assert!(note.velocity > 0.45, "{}", note.velocity);
    assert_eq!(r.notes(), [(1., 60, 1.)]);
    // Just inside the right edge.
    let edge = 2. - 3. / r.scale.x;
    r.stroke(
        PointerButton::Primary,
        Modifiers::ALT,
        &[(edge, 60), (2.5, 60), (3., 60)],
    );
    assert_eq!(r.notes().len(), 1);
}

#[test]
fn wheel_on_an_existing_note_survives_toolbar_writeback() {
    let mut r = Roll::new(Pen::Select);
    r.h.studio.selected_mut().unwrap().add(60, 1., 1., 0.5);
    r.h.tick(vec![]);
    let at = r.at(1.5, 60);
    r.h.tick(vec![Event::PointerMoved(at)]);
    r.button(at, PointerButton::Primary, true, Modifiers::NONE);
    let at = r.at(2.5, 60);
    r.h.tick(vec![Event::PointerMoved(at)]);
    assert!(r.h.studio.note_drag.is_some());
    r.h.tick(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., 80.),
        modifiers: Modifiers::NONE,
    }]);
    r.button(at, PointerButton::Primary, false, Modifiers::NONE);
    assert!(r.h.studio.selected().unwrap().notes[0].velocity > 0.5);
}

#[test]
fn alt_drags_a_copy_and_the_wheel_sets_the_velocity() {
    let mut r = Roll::new(Pen::Select);
    r.h.studio.selected_mut().unwrap().add(60, 1., 1., 0.5);
    r.h.tick(vec![]);
    let alt = Modifiers::ALT;
    r.stroke(
        PointerButton::Primary,
        alt,
        &[(1.5, 60), (2.5, 60), (3.5, 60)],
    );
    assert_eq!(r.notes(), [(1., 60, 1.), (3., 60, 1.)]);
    let at = r.at(6.1, 64);
    r.h.studio.pen = Pen::Draw;
    r.h.studio.snap = Snap::from(1.);
    r.h.studio.note = None;
    r.h.studio.notes_selected.clear();
    r.h.tick(vec![]);
    let before = r.h.studio.velocity;
    r.button(at, PointerButton::Primary, true, Modifiers::NONE);
    for _ in 0..2 {
        r.h.tick(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., 80.),
            modifiers: Modifiers::NONE,
        }]);
    }
    for _ in 0..20 {
        r.h.tick(vec![]);
    }
    r.button(at, PointerButton::Primary, false, Modifiers::NONE);
    let last = r.h.studio.selected().unwrap().notes[2];
    assert!(last.velocity > before + 0.05, "{}", last.velocity);
}
