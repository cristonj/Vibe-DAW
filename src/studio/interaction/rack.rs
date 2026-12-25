//! Patterns for the whole rack: drawing one, repeating it and changing a copy.

use super::*;
use crate::edit::rack_patterns;

struct Rack {
    h: Harness,
}
impl Rack {
    /// A kit and a bass with nothing written yet.
    fn new() -> Self {
        let mut h = Harness::new(1440., 1.);
        let s = &mut h.studio;
        s.project.tracks.truncate(2);
        for (t, sound) in s.project.tracks.iter_mut().zip([Sound::Drums, Sound::Bass]) {
            (t.sound, t.name) = (sound, format!("{sound:?}"));
            t.clips.clear();
        }
        s.project.cues.clear();
        s.select(0, None);
        s.dock = Dock::Rack;
        s.snap = 0.5.into();
        for _ in 0..3 {
            h.tick(vec![]);
        }
        h.studio.history.finish();
        Self { h }
    }
    fn choose(&mut self, menu: &str, item: &str) {
        self.h.click(menu);
        self.h.tick(vec![]);
        self.h.click(item);
        self.h.tick(vec![]);
    }
    /// The middle of a step. Rows are the kick, the snare, the hat and the bass.
    fn at(&mut self, row: usize, step: usize, steps: usize) -> Pos2 {
        self.h.tick(vec![]);
        let grid = self.h.studio.rack_grid();
        let cell = grid.width() / steps as f32;
        grid.min + vec2((step as f32 + 0.5) * cell, (row as f32 + 0.5) * 28.)
    }
    fn drag(&mut self, button: PointerButton, from: Pos2, to: Pos2) {
        let key = |pos, pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.h.tick(vec![Event::PointerMoved(from)]);
        self.h.tick(vec![key(from, true)]);
        self.h.tick(vec![Event::PointerMoved(from + vec2(9., 0.))]);
        self.h.tick(vec![Event::PointerMoved(to)]);
        self.h.tick(vec![key(to, false)]);
        self.h.tick(vec![]);
    }
    fn hits(&self, track: usize) -> Vec<(f32, usize)> {
        let clips = self.h.studio.project.tracks[track].clips.iter();
        let mut all: Vec<_> = clips.map(|c| (c.start, c.notes.len())).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }
}

#[test]
fn a_pattern_is_drawn_once_and_repeated_across_the_rack() {
    let mut r = Rack::new();
    r.choose("Bars of the song", "New pattern");
    assert!(r.h.studio.rack_shows().is_some());
    // One quick stroke fills every step it passes.
    let (a, b) = (r.at(0, 0, 8), r.at(0, 7, 8));
    r.drag(PointerButton::Primary, a, b);
    assert_eq!(r.hits(0), [(0., 8)]);
    r.h.click("Add after");
    r.h.tick(vec![]);
    assert_eq!(r.hits(0), [(0., 8), (4., 8)]);
    // The bass joins in the second copy and plays in the first as well.
    let c = r.at(3, 2, 8);
    r.h.tick(vec![Event::PointerMoved(c)]);
    r.drag(PointerButton::Primary, c, c);
    assert_eq!(r.hits(1), [(0., 1), (4., 1)]);
    assert_eq!(r.h.studio.clips_selected.len(), 2);
    // Dragging with the right button clears, in one undo step.
    let (a, b) = (r.at(0, 2, 8), r.at(0, 5, 8));
    r.drag(PointerButton::Secondary, a, b);
    assert_eq!(r.hits(0), [(0., 4), (4., 4)]);
    r.h.studio.perform(Action::Undo).unwrap();
    r.h.tick(vec![]);
    assert_eq!(r.hits(0), [(0., 8), (4., 8)]);
}

#[test]
fn an_empty_pattern_can_be_opened_again_for_its_first_step() {
    let mut r = Rack::new();
    r.choose("Bars of the song", "New pattern");
    let id = r.h.studio.rack_shows().unwrap();
    r.choose("Pattern 1", "Bars of the song");
    assert_eq!(r.h.studio.rack_shows(), None);
    r.h.studio.open_rack_pattern(id);
    let a = r.at(0, 0, 8);
    assert_eq!(r.h.studio.rack_shows(), Some(id));
    r.drag(PointerButton::Primary, a, a);
    assert_eq!(r.hits(0), [(0., 1)]);
}

#[test]
fn a_variation_keeps_the_first_pattern_and_the_menu_switches_between_them() {
    let mut r = Rack::new();
    r.choose("Bars of the song", "New pattern");
    let a = r.at(0, 0, 8);
    r.drag(PointerButton::Primary, a, a);
    r.choose("Pattern 1", "New variation after it");
    let b = r.at(1, 4, 8);
    r.drag(PointerButton::Primary, b, b);
    assert_eq!(r.hits(0), [(0., 1), (4., 2)]);
    let all = rack_patterns(&r.h.studio.project);
    assert_eq!(r.h.studio.rack_shows(), Some(all[1].id));
    r.h.studio.open_rack_pattern(all[0].id);
    r.h.tick(vec![]);
    assert_eq!(r.h.studio.rack_shows(), Some(all[0].id));
    // Undoing the pattern away leaves the rack on the song.
    for _ in 0..4 {
        r.h.studio.perform(Action::Undo).unwrap();
        r.h.tick(vec![]);
    }
    assert!(rack_patterns(&r.h.studio.project).is_empty());
    assert_eq!(r.h.studio.rack_shows(), None);
}
