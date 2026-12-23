//! The grid, zoom, and moving things by hand.

use super::*;
use crate::editor::Snap;

impl Harness {
    /// Drags with keys held, and lets go at the end.
    fn drag_with(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        self.tick(vec![Event::PointerMoved(from)]);
        self.tick(vec![button(from, true)]);
        for k in 1..=4 {
            let at = from.lerp(to, k as f32 / 4.);
            self.held(vec![Event::PointerMoved(at)], modifiers);
        }
        self.tick(vec![button(to, false)]);
        self.tick(vec![]);
    }
    /// A frame with keys held.
    fn held(&mut self, events: Vec<Event>, modifiers: Modifiers) -> FullOutput {
        let raw = RawInput {
            modifiers,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        self.ctx
            .run(raw, |ctx| self.studio.update(ctx, &mut self.frame))
    }
    /// One clip at the start, and where its name is.
    fn one_clip() -> (Self, Pos2) {
        let mut h = Harness::new(1440., 1.);
        let mut p = Project::demo();
        p.tracks.truncate(2);
        p.cues.clear();
        for t in &mut *p.tracks {
            t.sound = Sound::Keys;
            t.clips.clear();
        }
        let mut c = Clip::new("Held", 0., 4.);
        c.add(60, 0., 1., 0.8);
        p.tracks[0].clips.push(c);
        h.studio.reset(p, None);
        for _ in 0..3 {
            h.tick(vec![]);
        }
        let at = Self::spots(&h.tick(vec![]), "Held")
            .into_iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        (h, at)
    }
    fn start(&self) -> f32 {
        self.studio.project.tracks[0].clips[0].start
    }
}

#[test]
fn clips_have_their_own_grid_and_shift_ignores_it() {
    let (mut h, at) = Harness::one_clip();
    let to = at + vec2(150., 0.);
    h.studio.panes.arrange_grid = Some(Snap::BAR);
    h.drag_with(at, to, Modifiers::NONE);
    let snapped = h.start();
    assert!(snapped > 0. && snapped % 4. == 0., "{snapped}");
    assert_eq!(h.studio.snap, Snap::SIXTEENTH);
    h.studio.perform(Action::Undo).unwrap();
    h.tick(vec![]);
    h.drag_with(at, to, Modifiers::SHIFT);
    let free = h.start();
    assert!(free > 0. && free % 0.25 != 0., "{free}");
}
