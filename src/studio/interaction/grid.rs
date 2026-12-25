//! The grid, zoom, and moving things by hand.

use super::*;
use crate::editor::{Snap, draw::Pen};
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

impl Harness {
    /// Drops a file at a spot, the way Windows reports it.
    fn drop_file(&mut self, path: &std::path::Path, at: Pos2) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events: vec![Event::PointerMoved(at)],
            dropped_files: vec![DroppedFile {
                path: Some(path.into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let _ = self
            .ctx
            .run(raw, |ctx| self.studio.update(ctx, &mut self.frame));
        for _ in 0..400 {
            self.tick(vec![]);
            if self.studio.file_job.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.tick(vec![]);
        assert!(self.studio.error.is_none(), "{:?}", self.studio.error);
    }
    /// How wide a beat is, measured by moving the clip named "Held".
    fn beat_width(&mut self, at: Pos2) -> f32 {
        self.studio.project.tracks[0].clips[0].start = 4.;
        self.tick(vec![]);
        let moved = Self::spots(&self.tick(vec![]), "Held");
        self.studio.project.tracks[0].clips[0].start = 0.;
        self.tick(vec![]);
        let x = moved.iter().find(|p| (p.y - at.y).abs() < 1.).unwrap().x;
        (x - at.x) / 4.
    }
}

fn wav(path: &std::path::Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..4800 {
        w.write_sample((i % 100) as i16 * 100).unwrap();
    }
    w.finalize().unwrap();
}

#[test]
fn dropped_files_land_under_the_pointer() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, at) = Harness::one_clip();
    let to = at + vec2(8. * h.beat_width(at), 0.);
    h.studio.project.tracks[0].clips.clear();
    h.studio.project.tracks[0].sound = Sound::Audio;
    let path = dir.path().join("Take.wav");
    wav(&path);
    h.tick(vec![]);
    h.studio.panes.arrange_grid = Some(Snap::BAR);
    h.drop_file(&path, to);
    let first = h.studio.project.tracks[0].clips[0].start;
    assert_eq!(first, 8.);
    assert_eq!(h.studio.project.tracks.len(), 2);
    assert_eq!((h.studio.track, h.studio.clip), (0, Some(0)));
    // There is no room there now, so it gets its own track.
    h.drop_file(&path, to);
    assert_eq!(h.studio.project.tracks.len(), 3);
    assert_eq!(h.studio.project.tracks[2].clips[0].start, first);
    h.studio.perform(Action::Undo).unwrap();
    assert_eq!(h.studio.project.tracks.len(), 2);
}

#[test]
fn a_clip_held_at_the_edge_scrolls_and_stays_under_the_pointer() {
    let (mut h, at) = Harness::one_clip();
    h.studio.zoom = 4.;
    for _ in 0..3 {
        h.tick(vec![]);
    }
    let beat = h.beat_width(at);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let edge = pos2(h.size.x - 12., at.y);
    h.tick(vec![Event::PointerMoved(at)]);
    h.tick(vec![button(at, true)]);
    h.tick(vec![Event::PointerMoved(at + vec2(40., 0.))]);
    h.tick(vec![Event::PointerMoved(edge)]);
    let before = h.studio.lane.offset;
    for _ in 0..30 {
        h.tick(vec![]);
    }
    let offset = h.studio.lane.offset;
    assert!(offset > before + 100., "{offset}");
    h.tick(vec![button(edge, false)]);
    h.tick(vec![]);
    let want = (edge.x - at.x + offset) / beat;
    assert!((h.start() - want).abs() <= 1., "{} {want}", h.start());
}

#[test]
fn a_box_with_shift_adds_to_the_selection() {
    let (mut h, at) = Harness::one_clip();
    let mut c = Clip::new("Later", 16., 4.);
    c.add(60, 0., 1., 0.8);
    h.studio.project.tracks[1].clips.push(c);
    h.studio.select(0, Some(0));
    h.tick(vec![]);
    let later = Harness::spots(&h.tick(vec![]), "Later")
        .into_iter()
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    let from = later - vec2(30., 0.);
    assert!(from.x > at.x);
    h.drag_with(from, later + vec2(10., 4.), Modifiers::NONE);
    assert_eq!(h.studio.clips_selected, [(1, 0)].into());
    h.studio.select(0, Some(0));
    h.held(vec![], Modifiers::SHIFT);
    h.tick(vec![Event::PointerMoved(from)]);
    h.held(
        vec![Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::SHIFT,
        }],
        Modifiers::SHIFT,
    );
    for k in 1..=4 {
        let to = from.lerp(later + vec2(10., 4.), k as f32 / 4.);
        h.held(vec![Event::PointerMoved(to)], Modifiers::SHIFT);
    }
    assert_eq!(h.studio.clips_selected, [(0, 0), (1, 0)].into());
}

#[test]
fn a_left_edge_moves_starts_and_keeps_ends() {
    let mut h = Harness::piano_roll([60, 58, 56]);
    let key = h.studio.project.key.clone();
    h.studio.snap = 0.25.into();
    let out = h.tick(vec![]);
    let name = crate::model::pitch_name_in(60, &key);
    let text = Harness::spots(&out, &name)
        .into_iter()
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    // The name sits just inside the note, which starts on beat 1.
    let grid = |h: &mut Harness| {
        let c = h.studio.selected().unwrap();
        c.notes
            .iter()
            .map(|n| (n.start, n.duration))
            .collect::<Vec<_>>()
    };
    let edge = out.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Rect(r) if r.rect.contains(text) && r.rect.height() < 40. => Some(r.rect),
        _ => None,
    });
    let note = edge.min_by(|a, b| a.width().total_cmp(&b.width())).unwrap();
    let from = pos2(note.left() + 2., note.center().y);
    let beat = (note.width() + 2.) / 2.;
    h.drag(from, from - vec2(beat * 0.5, 0.));
    assert_eq!(grid(&mut h), [(0.5, 2.5), (1., 2.), (1., 2.)]);
    let c = h.studio.selected_mut().unwrap();
    (c.notes[0].start, c.notes[0].duration) = (1., 2.);
    h.studio.note = Some(0);
    h.studio.notes_selected = [0, 1].into();
    h.tick(vec![]);
    h.drag(from, from + vec2(beat, 0.));
    assert_eq!(grid(&mut h), [(2., 1.), (2., 1.), (1., 2.)]);
}

#[test]
fn drum_steps_paint_and_clear_in_one_stroke() {
    let mut h = Harness::drum_edit(false);
    h.studio.selected_mut().unwrap().notes.clear();
    h.studio.snap = 0.25.into();
    h.tick(vec![]);
    let kick = Harness::ink(&h.tick(vec![]), "Kick");
    let from = pos2(kick.left() + 80., kick.center().y);
    h.studio.history.finish();
    let steps = |h: &Harness| h.studio.selected().unwrap().notes.len();
    let to = from + vec2(300., 0.);
    h.drag(from, to);
    let painted = steps(&h);
    assert!(painted >= 4, "{painted}");
    let mut starts: Vec<_> = (h.studio.selected().unwrap().notes.iter())
        .map(|n| n.start)
        .collect();
    starts.sort_by(f32::total_cmp);
    assert!(starts.windows(2).all(|w| w[1] - w[0] == 0.25), "{starts:?}");
    h.drag(from, to);
    assert_eq!(steps(&h), 0);
    h.studio.perform(Action::Undo).unwrap();
    assert_eq!(steps(&h), painted);
    h.studio.perform(Action::Undo).unwrap();
    assert_eq!(steps(&h), 0);
}

#[test]
fn drawing_sets_the_length_and_octaves_step_the_view() {
    let mut h = Harness::piano_roll([60, 58, 56]);
    h.studio.selected_mut().unwrap().notes.clear();
    h.studio.snap = 0.5.into();
    h.key(Key::B);
    assert!(h.studio.pen == Pen::Draw);
    h.tick(vec![]);
    let row = Harness::ink(&h.tick(vec![]), "C4");
    let from = pos2(row.left() + 150., row.center().y);
    h.drag(from, from + vec2(200., 0.));
    let notes = h.studio.selected().unwrap().notes.to_vec();
    assert_eq!(notes.len(), 1);
    let long = notes[0].duration;
    assert!(long > 0.5 && long % 0.5 == 0., "{notes:?}");
    assert_eq!(notes[0].start % 0.5, 0.);
    h.key(Key::B);
    let top = h.studio.pitch_top;
    // The upward octave arrow above the keys (skipping downward menu chevrons).
    let out = h.tick(vec![]);
    let arrows = out.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Path(p)
            if p.points.len() == 3
                && p.points[2].x - p.points[0].x == 8.
                && p.points[1].y < p.points[0].y =>
        {
            Some(p.points[1])
        }
        _ => None,
    });
    let near = arrows.filter(|p| (p.x - row.left()).abs() < 60. && p.y < row.top());
    let up = near.max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    h.click_at(up);
    h.tick(vec![]);
    assert_eq!(h.studio.pitch_top, top + 12);
}

#[test]
fn velocity_changes_keep_accents() {
    let mut h = Harness::piano_roll([60, 58, 56]);
    let c = h.studio.selected_mut().unwrap();
    c.notes[0].velocity = 0.4;
    c.notes[1].velocity = 0.8;
    h.studio.note = Some(0);
    h.studio.notes_selected = [0, 1].into();
    h.studio.shift_velocities(0.5);
    let v = |h: &Harness, i: usize| h.studio.selected().unwrap().notes[i].velocity;
    assert!((v(&h, 0) - 0.6).abs() < 1e-3 && (v(&h, 1) - 1.).abs() < 1e-3);
    h.studio.shift_velocities(-1.);
    assert!((v(&h, 1) - v(&h, 0) - 0.4).abs() < 1e-3 && v(&h, 0) >= 0.049);
}
