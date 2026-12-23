//! The grid, zoom, and moving things by hand.

use super::*;
use crate::editor::Snap;
use crate::studio::panes::Panes;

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

impl Harness {
    fn wheel(&mut self, at: Pos2, by: f32, modifiers: Modifiers) {
        self.held(vec![Event::PointerMoved(at)], modifiers);
        let turn = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., by),
            modifiers,
        };
        self.held(vec![turn], modifiers);
        // The wheel glides to a stop.
        for _ in 0..20 {
            self.held(vec![], modifiers);
        }
    }
}

#[test]
fn the_wheel_zooms_around_the_pointer() {
    let mut h = Harness::new(1440., 1.);
    h.studio.reset(Project::demo(), None);
    h.studio.zoom = 4.;
    h.studio.lane.offset = 600.;
    h.tick(vec![]);
    let width = 1000.;
    let at = pos2(500., 200.);
    let ppb = |h: &Harness| h.studio.arrangement_scale(width).1 / h.studio.zoom;
    let left = 10. + h.studio.panes.headers(width);
    let beat = |h: &Harness| (h.studio.lane.offset + at.x - left - 10.) / h.studio.zoom;
    let (before, zoom) = (beat(&h), h.studio.zoom);
    h.wheel(at, 60., Modifiers::COMMAND);
    assert!(h.studio.zoom > zoom * 1.1);
    assert!(
        ppb(&h) > 0. && (beat(&h) - before).abs() < 3.,
        "{} {before}",
        beat(&h)
    );
    // Alt changes the height of the tracks and never scrolls or zooms.
    let (zoom, offset) = (h.studio.zoom, h.studio.lane.offset);
    h.wheel(at, 60., Modifiers::ALT);
    let tall = h.studio.panes.track_height.unwrap();
    h.wheel(at, 60., Modifiers::ALT);
    assert!(h.studio.panes.track_height.unwrap() > tall);
    assert_eq!((h.studio.zoom, h.studio.lane.offset), (zoom, offset));
}

#[test]
fn zooming_keeps_the_playhead_locked_to_the_middle() {
    let mut h = Harness::new(1440., 1.);
    h.studio.reset(Project::demo(), None);
    h.studio.zoom = 6.;
    let go = |h: &mut Harness| {
        h.studio.playing = true;
        h.studio.beat = 20.;
        h.tick(vec![]);
        h.studio.lane.offset
    };
    go(&mut h);
    let middle = go(&mut h);
    let at = pos2(400., 200.);
    for modifiers in [Modifiers::COMMAND, Modifiers::ALT] {
        h.studio.playing = true;
        h.wheel(at, 50., modifiers);
        go(&mut h);
    }
    h.studio.zoom_by = Some(0.);
    go(&mut h);
    h.studio.zoom = 6.;
    assert!((go(&mut h) - middle).abs() < 1.);
    assert!((go(&mut h) - middle).abs() < 1., "still locked");
}

#[test]
fn fit_and_zoom_to_selection_show_what_they_name() {
    let (mut h, _) = Harness::one_clip();
    h.studio.project.tracks[1]
        .clips
        .push(Clip::new("Far", 1200., 4.));
    h.studio.zoom_by = Some(0.);
    h.tick(vec![]);
    let (left, _, total) = h.studio.arrangement_scale(1000.);
    assert!(h.studio.zoom < 1. && total >= left && h.studio.lane.offset == 0.);
    h.studio.select(1, Some(0));
    h.key(Key::Z);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    assert!(!Harness::spots(&out, "Far").is_empty());
    assert!(h.studio.zoom > 5.);
}

#[test]
fn rows_resize_from_a_header_edge_and_old_layouts_still_load() {
    let old = r#"{"collapsed":false,"tracks_hidden":false,"track_width":216.0}"#;
    let panes: Panes = serde_json::from_str(old).unwrap();
    assert!(panes.track_width == Some(216.) && panes.track_height.is_none());
    let (mut h, name) = Harness::one_clip();
    h.studio.panes.track_height = Some(60.);
    h.studio.project.tracks[0].name = "Row one".into();
    h.studio.project.tracks[1].name = "Row two".into();
    h.tick(vec![]);
    let row = |h: &mut Harness, name| {
        let out = h.tick(vec![]);
        let mut all = Harness::spots(&out, name);
        all.sort_by(|a, b| a.y.total_cmp(&b.y));
        all[0]
    };
    let (one, two) = (row(&mut h, "Row one"), row(&mut h, "Row two"));
    assert!((two.y - one.y - 60.).abs() < 1.);
    // The name sits nine points above the middle of a row.
    let edge = pos2(one.x, one.y + 9. + 28.);
    h.drag_with(edge, edge + vec2(0., 40.), Modifiers::NONE);
    let grown = row(&mut h, "Row two").y - row(&mut h, "Row one").y;
    assert!((grown - 100.).abs() < 2., "{grown}");
    assert!(name.x > 0. && !h.studio.dirty);
}

#[test]
fn double_clicking_a_tab_fills_the_window_with_the_editor() {
    let mut h = Harness::new(1440., 1.);
    let tab = Harness::ink(&h.tick(vec![]), "Mixer").center();
    h.click_at(tab);
    h.click_at(tab);
    assert!(h.studio.panes.editor_full);
    let up = Harness::ink(&h.tick(vec![]), "Mixer").center();
    assert!(up.y < tab.y - 100.);
    for _ in 0..60 {
        h.tick(vec![]);
    }
    h.click_at(up);
    h.click_at(up);
    h.tick(vec![]);
    let back = Harness::ink(&h.tick(vec![]), "Mixer").center();
    assert!((back.y - tab.y).abs() < 1.);
}

#[test]
fn a_wide_range_of_notes_fits_when_a_clip_opens() {
    let mut h = Harness::piano_roll([90, 60, 36]);
    // Clips opened before their notes arrived keep the plain height.
    h.click("Fit notes");
    h.tick(vec![]);
    assert!(h.studio.panes.pitch_height.is_none());
    assert_eq!(h.studio.pitch_top, 91);
}
