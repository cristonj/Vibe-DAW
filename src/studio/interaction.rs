//! Drive complete studio frames with synthetic pointer and keyboard input.

use super::*;
use eframe::App;

mod arrows;
mod clipboard;
mod drawing;
mod editing;
mod find;
mod grid;
mod guide;
mod keys;
mod metronome;
mod mixer;
mod rack;
mod song_key;
mod tempo;

struct Harness {
    ctx: Context,
    studio: Studio,
    frame: eframe::Frame,
    size: Vec2,
    scale: f32,
}
impl Harness {
    fn new(width: f32, scale: f32) -> Self {
        let ctx = Context::default();
        let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        // Headless tests have no Win32 handle to subclass. Render the same
        // integrated header that is active in a desktop window.
        studio.integrated_header = true;
        let frame = eframe::Frame::_new_kittest();
        let mut ui = Self {
            ctx,
            studio,
            frame,
            size: vec2(width, 680.),
            scale,
        };
        for _ in 0..3 {
            ui.tick(vec![]);
        }
        ui
    }
    fn tick(&mut self, events: Vec<Event>) -> FullOutput {
        let mut raw = RawInput {
            modifiers: events
                .iter()
                .find_map(|event| match event {
                    Event::PointerButton { modifiers, .. } | Event::Key { modifiers, .. } => {
                        Some(*modifiers)
                    }
                    _ => None,
                })
                .unwrap_or_default(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        self.studio.guide.send(&mut raw);
        raw.viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(self.scale);
        self.ctx
            .run(raw, |ctx| self.studio.update(ctx, &mut self.frame))
    }
    fn ink(out: &FullOutput, caption: &str) -> Rect {
        out.shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == caption => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("No visible {caption:?}"))
    }
    /// The middle of a label's capitals, the line that a row shares.
    fn caps(out: &FullOutput, caption: &str) -> f32 {
        out.shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == caption => Some(cap_center(t)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("No visible {caption:?}"))
    }
    fn click(&mut self, caption: &str) -> FullOutput {
        let pos = Self::ink(&self.tick(vec![]), caption).center();
        self.click_at(pos)
    }
    fn click_at(&mut self, pos: Pos2) -> FullOutput {
        self.pointer_click(pos, PointerButton::Primary)
    }
    fn pointer_click(&mut self, pos: Pos2, button: PointerButton) -> FullOutput {
        for pressed in [true, false] {
            self.tick(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.tick(vec![])
    }
    fn drag(&mut self, from: Pos2, to: Pos2) {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.tick(vec![Event::PointerMoved(from)]);
        self.tick(vec![button(from, true)]);
        self.tick(vec![Event::PointerMoved(to)]);
        self.tick(vec![button(to, false)]);
    }
    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.tick(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
    }

    fn lyrics() -> Self {
        let mut h = Harness::new(1000., 1.25);
        h.studio.dock = Dock::Cues;
        h.studio.project.cues.clear();
        h.tick(vec![]);
        h.tick(vec![]);
        h
    }

    fn piano_roll(pitches: [u8; 3]) -> Self {
        let mut h = Harness::new(1400., 1.);
        let c = h.studio.selected_mut().unwrap();
        c.notes.clear();
        for pitch in pitches {
            c.add(pitch, 1., 2., 0.8);
        }
        h.studio.dock = Dock::Editor;
        h.studio.pitch_top = 63;
        for _ in 0..3 {
            h.tick(vec![]);
        }
        h
    }
}

// Project tabs and workspace dividers

#[test]
fn dragging_tabs_preserves_the_active_song() {
    let mut h = Harness::new(1200., 1.);
    h.studio.workspace_action(Action::New);
    h.studio.workspace_action(Action::New);
    let id = h.studio.workspace.id;
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let first = Harness::ink(&out, "Afterglow").center();
    let last = Harness::ink(&out, "Untitled 2").right_center();
    h.drag(first, last + vec2(30., 0.));
    assert_eq!(h.studio.project_at(2).0.name, "Afterglow");
    assert_eq!(h.studio.workspace.id, id);
    assert_eq!(h.studio.project_index(), 1);
    let out = h.tick(vec![]);
    h.drag(
        Harness::ink(&out, "Untitled 2").center(),
        first - vec2(26., 0.),
    );
    assert_eq!(h.studio.project_index(), 0);
    assert_eq!(h.studio.workspace.id, id);
}

/// The demo in the first tab, changed and saved at `path`, and a new song in front.
fn dirty_background_tab(path: &std::path::Path) -> (Harness, u64) {
    let mut h = Harness::new(1200., 1.);
    files::save(&h.studio.project, path).unwrap();
    h.studio.path = Some(path.to_owned());
    h.studio.project.bpm += 1.;
    h.studio.changed();
    assert!(h.studio.dirty);
    h.studio.workspace_action(Action::New);
    h.tick(vec![]);
    let front = h.studio.workspace.id;
    (h, front)
}
fn middle_click(h: &mut Harness, caption: &str) {
    let out = h.tick(vec![]);
    h.pointer_click(Harness::ink(&out, caption).center(), PointerButton::Middle);
    for _ in 0..4 {
        h.tick(vec![]);
    }
}

#[test]
fn closing_a_background_tab_asks_about_it_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    for answer in ["Cancel", "Discard changes", "Save"] {
        let path = dir.path().join(format!("{answer}.vibe"));
        let (mut h, front) = dirty_background_tab(&path);
        let bpm = h.studio.project_at(0).0.bpm;
        middle_click(&mut h, "Afterglow");
        // The song in question is the one on screen.
        assert!(h.studio.pending.is_some(), "{answer}");
        assert_eq!(h.studio.project.name, "Afterglow");
        // The toolbar has a Save of its own. The prompt is drawn after it.
        let out = h.tick(vec![]);
        let at = out
            .shapes
            .iter()
            .rev()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == answer => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            });
        h.click_at(at.unwrap());
        for _ in 0..2000 {
            h.tick(vec![]);
            if h.studio.workspace.id == front && h.studio.file_job.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(h.studio.workspace.id, front, "{answer}");
        assert!(h.studio.pending.is_none() && h.studio.error.is_none());
        if answer == "Cancel" {
            assert_eq!(h.studio.project_count(), 2);
            let (song, _, dirty) = h.studio.project_at(0);
            assert!(dirty && song.name == "Afterglow");
        } else {
            assert_eq!(h.studio.project_count(), 1);
        }
        let saved = files::load(&path).unwrap().0.bpm;
        assert_eq!(saved == bpm, answer == "Save", "{answer}");
    }
}

#[test]
fn every_tab_has_a_close_button_and_middle_click_closes() {
    let mut h = Harness::new(1200., 1.);
    h.studio.workspace_action(Action::New);
    h.studio.workspace_action(Action::New);
    let last = h.studio.workspace.id;
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let name = Harness::ink(&out, "Untitled 2");
    h.studio.switch_project(0);
    let front = h.studio.workspace.id;
    h.tick(vec![]);
    // The button sits at the right of the last tab, past its name.
    for x in (0..20).rev() {
        h.click_at(name.right_center() + vec2(x as f32 * 6., 0.));
        h.tick(vec![]);
        h.tick(vec![]);
        if h.studio.project_count() == 2 {
            break;
        }
    }
    assert_eq!(h.studio.project_count(), 2);
    assert!((0..2).all(|i| h.studio.tab_id(i) != last));
    assert_eq!(h.studio.workspace.id, front);
    middle_click(&mut h, "Untitled");
    assert_eq!(h.studio.project_count(), 1);
    assert_eq!(h.studio.workspace.id, front);
}

#[test]
fn a_single_project_tab_accepts_rename_without_a_save_dialog() {
    let mut h = Harness::new(1320., 1.25);
    assert_eq!(h.studio.project_count(), 1);
    h.key(Key::F2);
    h.tick(vec![Event::Text("Daybreak".into())]);
    h.key(Key::Enter);
    assert_eq!(h.studio.project.name, "Daybreak");
    assert!(h.studio.dirty && h.studio.pending.is_none());
    Harness::ink(&h.tick(vec![]), "Daybreak");
}

#[test]
fn producer_keeps_the_width_set_by_the_divider() {
    for scale in [1.25, 1., 1.5, 2.] {
        let mut h = Harness::new(1600., scale);
        let panel = |h: &Harness| {
            containers::panel::PanelState::load(&h.ctx, Id::new("producer"))
                .unwrap()
                .rect
        };
        let start = panel(&h).left_center();
        let end = pos2(h.size.x - 310., start.y);
        h.drag(start, end);
        let released = panel(&h);
        for _ in 0..12 {
            h.tick(vec![]);
        }
        assert_eq!(panel(&h), released, "width drift at {scale}x");
        assert!((released.left() - end.x).abs() * scale <= 1.);
        h.studio.producer.example();
        h.studio
            .producer
            .example_title(&"Wide thread name ".repeat(6));
        h.tick(vec![]);
        assert_eq!(panel(&h), released);
        h.click("Threads");
        assert!(h.studio.workspace.browser);
        assert_eq!(panel(&h), released);
        h.key(Key::Escape);
        h.drag(panel(&h).left_center(), pos2(h.size.x - 200., start.y));
        h.tick(vec![]);
        assert_eq!(panel(&h).width(), 288.);
    }
}

#[test]
fn editor_divider_and_collapse_keep_one_height_across_tabs() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut h = Harness::new(1440., scale);
        h.size.y = 910.;
        let dock = |h: &Harness| {
            let s = &h.studio;
            let key = Id::new(("dock", s.workspace.id, s.panes.collapsed));
            containers::panel::PanelState::load(&h.ctx, key)
                .unwrap()
                .rect
        };
        h.click("Notes & lyrics");
        let initial = dock(&h);
        h.drag(
            initial.center_top(),
            pos2(initial.center().x, initial.bottom() - 288.),
        );
        h.tick(vec![]);
        let resized = dock(&h);
        assert!((resized.height() - 288.).abs() < 1., "{resized:?}");
        let out = h.click_at(resized.right_top() + vec2(-27., 23.));
        assert!(h.studio.panes.collapsed && dock(&h).height() == 46.);
        assert!(
            !out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Go to"))
        );
        for name in ["Mixer", "Automation", "Piano roll", "Notes & lyrics"] {
            h.click(name);
            assert!(!h.studio.panes.collapsed);
            assert_eq!(dock(&h), resized, "{name} moved the divider at {scale}x");
        }
        h.drag(resized.center_top(), pos2(resized.center().x, 0.));
        let out = h.tick(vec![]);
        assert!(dock(&h).top() >= Harness::ink(&out, "Arrangement").bottom() + 100.);
        assert!(!h.studio.dirty);
    }
}

#[test]
fn track_divider_hides_and_restores_without_moving_automation_off_grid() {
    for (w, scale) in [(1000., 1.25), (1440., 1.), (1700., 2.)] {
        let mut h = Harness::new(w, scale);
        let out = h.click("Automation");
        let y = Harness::ink(&out, "5  TRACKS").center().y;
        let drag = pos2(if w < 1200. { 173. } else { 212. }, y);
        h.drag(drag, pos2(246., y));
        let saved = h.studio.panes.track_width.unwrap();
        assert!((saved - 236.).abs() < 1.);
        let out = h.tick(vec![]);
        let toggle = pos2(25., Harness::ink(&out, "Arrangement").center().y);
        for hidden in [true, false] {
            let out = h.click_at(toggle);
            assert_eq!(h.studio.panes.tracks_hidden, hidden);
            assert_eq!(h.studio.panes.track_width, Some(saved));
            let shown = out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "5  TRACKS"));
            assert_ne!(shown, hidden);
            let bars: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == "3" => Some(t.pos.x),
                    _ => None,
                })
                .collect();
            assert_eq!(bars.len(), 2);
            assert!((bars[0] - bars[1]).abs() * scale <= 1.);
        }
        assert!(!h.studio.dirty);
    }
}

// Settings, threads and plugin windows

#[test]
fn settings_shows_workspace_sound_and_provider_controls() {
    let mut h = Harness::new(1000., 1.25);
    h.studio.panes.tracks_hidden = true;
    h.studio.panes.collapsed = true;
    h.studio.show_producer = false;
    h.tick(vec![Event::Key {
        key: Key::Comma,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    assert!(h.studio.settings_open);
    for _ in 0..3 {
        h.tick(vec![]);
    }
    let out = h.tick(vec![]);
    for name in ["Workspace", "Audio & MIDI", "Shortcuts", "Updates & about"] {
        assert!(Harness::ink(&out, name).right() < 1000.);
    }
    h.click("Reset layout");
    assert!(!h.studio.panes.tracks_hidden && !h.studio.panes.collapsed && h.studio.show_producer);
    h.key(Key::Escape);
    h.tick(vec![]);
    assert!(!h.studio.settings_open);
    h.click("File");
    for _ in 0..3 {
        h.tick(vec![]);
    }
    h.click("Settings…");
    assert!(h.studio.settings_open);
    for _ in 0..3 {
        h.tick(vec![]);
    }
    h.click("Providers");
    for _ in 0..3 {
        h.tick(vec![]);
    }
    assert!(Harness::ink(&h.tick(vec![]), "OpenAI · Codex").right() <= 1000.);
}

#[test]
fn thread_filters_keep_the_same_baseline_when_selecting() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut h = Harness::new(1000., scale);
        h.click("Threads");
        for caption in ["Working", "Attention", "All"] {
            let out = h.click(caption);
            let mut origins = out.shapes.iter().filter_map(|shape| match &shape.shape {
                Shape::Text(t) if matches!(t.galley.text(), "All" | "Working" | "Attention") => {
                    Some(t.pos.y)
                }
                _ => None,
            });
            let first = origins.next().expect("missing filter row");
            assert_eq!(origins.clone().count(), 2);
            assert!(origins.all(|y| ((y - first) * scale).abs() < 0.5));
        }
    }
}

#[test]
fn vst3_browser_and_rack_keep_the_title_clear_and_edits_undoable() {
    use crate::plugins::{self, Entry, Knob};
    let gain = std::sync::Arc::new(Entry {
        path: std::env::current_dir().unwrap().join("TestOnly.vst3"),
        name: "Stereo trim".into(),
        uid: "f".repeat(32),
        instrument: false,
        controls: vec![Knob {
            id: 4,
            name: "Input gain".into(),
            initial: 0.7,
            steps: 0,
        }],
        programs: None,
    });
    plugins::authorize(gain.clone()).unwrap();
    for scale in [1., 1.25, 1.5, 2.] {
        let mut h = Harness::new(1000., scale);
        h.click("VST 3");
        for _ in 0..3 {
            h.tick(vec![]);
        }
        let out = h.tick(vec![]);
        let title = Harness::ink(&out, "Velvet keys  /  VST 3");
        let scan = Harness::ink(&out, "Scan installed");
        assert!(scan.top() > title.bottom() + 20.);
        // Plug-ins are always folders on Linux, so there is no file to choose.
        let file = (!cfg!(target_os = "linux")).then_some("Choose file…");
        for caption in file.into_iter().chain(["Choose folder…"]) {
            let adjacent = Harness::ink(&out, caption);
            assert!((adjacent.center().y - scan.center().y).abs() * scale <= 1.5);
        }
        h.click("Add");
        for _ in 0..3 {
            h.tick(vec![]);
        }
        let out = h.tick(vec![]);
        let rack = Harness::ink(&out, "1   Stereo trim");
        let title = Harness::ink(&out, "Velvet keys  /  VST 3");
        assert!(title.bottom() + 10. < rack.top());
        let value = Harness::ink(&out, "Input gain");
        assert!(value.top() > rack.bottom());
        assert_eq!(h.studio.project.tracks[0].inserts.len(), 1);
        h.click("Remove");
        assert!(h.studio.project.tracks[0].inserts.is_empty());
        h.studio.perform(Action::Undo).unwrap();
        assert_eq!(h.studio.project.tracks[0].inserts.len(), 1);
        h.key(Key::Escape);
        assert!(
            !h.tick(vec![])
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Input gain"))
        );
    }
}

#[test]
fn floating_title_clicks_toggle_and_drags_respect_pin() {
    let mut h = Harness::new(1200., 1.25);
    h.studio.floating.master.open = true;
    h.studio.floating.master.position = Some([110., 90.]);
    for _ in 0..4 {
        h.tick(vec![]);
    }
    let title = |h: &mut Harness| Harness::ink(&h.tick(vec![]), "Master effects").center();
    let pos = title(&mut h);
    h.drag(pos, pos + vec2(35., 25.));
    let moved = title(&mut h);
    assert!(
        (moved - pos - vec2(35., 25.)).length() < 3.,
        "{pos:?} -> {moved:?}"
    );
    h.click("Master effects");
    assert!(h.studio.floating.master.collapsed);
    for _ in 0..3 {
        h.tick(vec![]);
    }
    h.studio.floating.master.pinned = true;
    let pos = title(&mut h);
    h.drag(pos, pos + vec2(40., 0.));
    assert!((title(&mut h) - pos).length() < 2.);
    h.click("Master effects");
    assert!(!h.studio.floating.master.collapsed);
}

#[test]
fn project_and_sound_headers_share_the_close_button_midline() {
    for scale in [1., 1.25, 1.5, 2.] {
        for caption in ["Projects", "Control sounds"] {
            let mut h = Harness::new(1000., scale);
            h.studio.projects.open = caption == "Projects";
            h.studio.sounds.open = caption == "Control sounds";
            for _ in 0..3 {
                h.tick(vec![]);
            }
            let out = h.tick(vec![]);
            let title = Harness::ink(&out, caption);
            assert!((title.center().x - 500.).abs() * scale <= 1.5);
            let padding = if caption == "Projects" { 488. } else { 292. } / 2. - 15.;
            let pos = title.center() + vec2(padding, 0.);
            let hover = h.tick(vec![Event::PointerMoved(pos + vec2(13., 0.))]);
            assert!(
                hover.shapes.iter().any(|s| {
                    let Shape::Mesh(m) = &s.shape else {
                        return false;
                    };
                    let bounds = m.calc_bounds();
                    m.texture_id == TextureId::default()
                        && bounds.contains(pos)
                        && (bounds.width() - 30. - 2. / scale).abs() < 0.1
                        && s.clip_rect.contains_rect(bounds)
                }),
                "clipped {caption} hover at {scale}"
            );
            for pressed in [true, false] {
                h.tick(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            assert!(
                !h.studio.projects.open && !h.studio.sounds.open,
                "{caption} close missed at {scale}"
            );
        }
    }
}

// Transport, menus and status readouts

#[test]
fn narrow_window_preserves_project_tempo_and_file_commands() {
    for (width, scale) in [
        (800., 1.),
        (800., 1.25),
        (800., 1.5),
        (800., 2.),
        (878., 1.25),
        (944., 1.5),
    ] {
        let mut h = Harness::new(width, scale);
        h.size.y = 620.;
        h.tick(vec![]);
        let out = h.tick(vec![]);
        let title = Harness::ink(&out, "Afterglow");
        let file = Harness::ink(&out, "File");
        let clock = Harness::ink(&out, "1.1.1");
        let tempo = Harness::ink(&out, "96.0");
        let unit = Harness::ink(&out, "BPM");
        let meter = Harness::ink(&out, "4/4");
        let start = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(r)
                    if r.rect.width() > 300.
                        && (r.rect.height() - 42.).abs() < 0.1
                        && r.rect.top() < 15. =>
                {
                    Some(r.rect.left())
                }
                _ => None,
            })
            .expect("transport");
        assert!(file.right() < start && title.center().y > 60. && title.center().y < 96.);
        assert_eq!(
            out.shapes
                .iter()
                .filter(|s| matches!(&s.shape, Shape::Text(t) if t.pos.y < 96. && t.galley.text() == "Afterglow"))
                .count(),
            1
        );
        assert!(clock.right() < tempo.left() || clock.bottom() < tempo.top());
        assert!(tempo.right() < unit.left() && unit.right() < meter.left());
        if width == 800. {
            h.click("File");
            let menu = h.tick(vec![]);
            for item in [
                "Export audio…",
                "Export MIDI…",
                "Undo",
                "Redo",
                "Settings…",
                "Credits",
            ] {
                let r = Harness::ink(&menu, item);
                let visible = menu.shapes.iter().any(|s| {
                    matches!(&s.shape, Shape::Text(t)
                    if t.galley.text() == item && s.clip_rect.contains_rect(r))
                });
                assert!(
                    visible && r.top() >= 45. && r.bottom() <= h.size.y,
                    "{item} at {scale}×: {r:?}"
                );
            }
            h.key(Key::Escape);
        }
        h.click("BPM");
        h.tick(vec![]);
        assert!(h.ctx.wants_keyboard_input());
        h.tick(vec![Event::Text("128.25".into())]);
        h.key(Key::Enter);
        assert_eq!(h.studio.project.bpm, 128.25);
    }
}

#[test]
fn transport_ink_and_popups_fit_at_desktop_scales() {
    for (width, scale) in [(1000., 1.), (1000., 1.25), (1160., 1.5), (1440., 2.)] {
        let mut h = Harness::new(width, scale);
        let out = h.tick(vec![]);
        let mut end = 0.;
        let compact_save = width == 1000.;
        for label in ["File", "1.1.1", "96.0", "BPM", "4/4", "Save", "Export"] {
            if label == "Save" && compact_save {
                continue;
            }
            let r = Harness::ink(&out, label);
            assert!(
                r.left() > end && r.right() < width,
                "{label} overlaps at {scale}x"
            );
            assert!(
                (Harness::caps(&out, label) - 30.).abs() * scale <= 2.1,
                "{label} {r:?} at {scale}x"
            );
            end = r.right();
        }
        for (button, last) in [("File", "Open demo"), ("Export", "All MIDI…")] {
            h.click(button);
            let popup = h.tick(vec![]);
            let row = Harness::ink(&popup, last);
            assert!(
                row.left() > 0. && row.right() < width && row.top() > 40. && row.bottom() < 680.
            );
            h.key(Key::Escape);
        }
    }
}
#[test]
fn clicking_the_transport_counter_switches_between_bars_and_time() {
    let mut h = Harness::new(1440., 1.);
    // 96 BPM: beat 5 is the second beat of bar 2, 3.125 seconds in.
    h.studio.beat = 5.;
    h.tick(vec![]);
    h.click("2.2.1");
    let shown = |out: &FullOutput| {
        let mut texts = out.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(t) if t.pos.y < 60. => Some(t.galley.text().to_owned()),
            _ => None,
        });
        texts.any(|t| t == "0:03.1")
    };
    assert!(shown(&h.tick(vec![])));
    h.click("0:03.1");
    let out = h.tick(vec![]);
    assert!(!shown(&out));
    Harness::ink(&out, "2.2.1");
}
#[test]
fn status_clock_and_editable_key_share_their_visible_centers_at_each_scale() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut h = Harness::new(1000., scale);
        let out = h.tick(vec![]);
        let clock = Harness::ink(&out, "0:00.0");
        let slash = Harness::ink(&out, "/");
        let total = Harness::ink(&out, "0:20.0");
        for label in ["0:00.0", "/", "0:20.0", "Unsaved project"] {
            let y = Harness::caps(&out, label);
            assert!(
                (y - (680. - 15.5)).abs() * scale < 1.1,
                "{label} {y} at {scale}x"
            );
        }
        let left = slash.left() - clock.right();
        let right = total.left() - slash.right();
        assert!((left - right).abs() * scale <= 1.5);
    }
}

#[test]
fn lyric_words_and_adjacent_editor_actions_share_baselines() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut h = Harness::new(1100., scale);
        h.studio.dock = Dock::Cues;
        h.studio.showcase_lyrics();
        h.tick(vec![]);
        let out = h.tick(vec![]);
        let baseline = |word: &str| {
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == word => {
                        let row = &t.galley.rows[0];
                        Some(t.pos.y + row.pos.y + row.glyphs[0].pos.y)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {word} at {scale}x"))
        };
        for word in ["window", "knows", "this", "song"] {
            assert!(
                (baseline(word) - baseline("Every")).abs() * scale < 0.51,
                "{word} at {scale}x"
            );
        }
        assert!((baseline("Prompter") - baseline("Sheet music")).abs() * scale < 0.51);
    }
}

#[test]
fn sheet_music_keeps_notation_inside_the_page() {
    for (width, scale) in [(860., 1.), (1000., 1.25), (1440., 1.5)] {
        let mut h = Harness::new(width, scale);
        h.studio.project = Project::demo();
        h.studio.open_score(&h.ctx);
        for _ in 0..3 {
            h.tick(vec![]);
        }
        for _ in 0..3 {
            let out = h.tick(vec![]);
            // Clefs, meters and noteheads.
            let music = |t: &str| t.starts_with(|c| ('\u{e050}'..='\u{e0ff}').contains(&c));
            let glyphs: Vec<_> = out
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape, Shape::Text(t) if music(t.galley.text())))
                .collect();
            assert!(!glyphs.is_empty(), "missing staff at {width}");
            let clip = glyphs[0].clip_rect;
            let sheet = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Rect(r)
                        if r.corner_radius.nw == 8
                            && r.rect.contains_rect(clip)
                            && r.rect.width() < width - 100. =>
                    {
                        Some(r.rect)
                    }
                    _ => None,
                })
                .expect("sheet background");
            assert!(
                glyphs
                    .iter()
                    .all(|g| g.clip_rect.right() <= sheet.right() - 8.),
                "notation exceeds right inset at {width}"
            );
            // A pinch over the music makes it larger.
            h.tick(vec![Event::PointerMoved(sheet.center()), Event::Zoom(1.12)]);
        }
    }
}
#[test]
fn zoom_buttons_stay_centered_while_scrubbing_and_reset_on_click() {
    let mut h = Harness::new(1000., 1.25);
    let at = Harness::ink(&h.tick(vec![]), "100%").center();
    h.drag(at, at + vec2(96., 0.));
    assert!((h.studio.zoom - 2.).abs() < 0.01);
    h.studio.zoom = 10.;
    let end = Harness::ink(&h.tick(vec![]), "1000%").center();
    assert!(at.distance(end) < 1.);
    h.click_at(end);
    assert_eq!(h.studio.zoom, 1.);
}
#[test]
fn tempo_still_accepts_click_and_keyboard_entry() {
    let mut h = Harness::new(1000., 1.25);
    h.click("BPM");
    h.tick(vec![]);
    assert!(h.ctx.wants_keyboard_input());
    h.tick(vec![Event::Text("128.25".into())]);
    h.key(Key::Enter);
    assert_eq!(h.studio.project.bpm, 128.25);
    let out = h.tick(vec![]);
    assert!(Harness::ink(&out, "128.25").right() < Harness::ink(&out, "BPM").left());
}
#[test]
fn meter_popup_targets_the_selected_bar_at_desktop_scales() {
    for (width, scale) in [(1000., 1.), (1000., 1.25), (1440., 2.)] {
        let mut h = Harness::new(width, scale);
        h.studio.beat = 5.;
        h.click("4/4");
        let out = h.tick(vec![]);
        let title = Harness::ink(&out, "Time signature");
        let from = Harness::ink(&out, "From bar");
        assert!(title.bottom() < from.top() && title.top() > 40.);
        let mut right = 0.;
        let mid = Harness::ink(&out, "7/8").center().y;
        for label in ["3/4", "5/4", "6/8", "7/8", "12/8"] {
            let ink = Harness::ink(&out, label);
            assert!(ink.left() > right && ink.right() < width);
            assert!((ink.center().y - mid).abs() * scale < 1.5);
            right = ink.right();
        }
        h.click("7/8");
        h.click("Apply 7/8");
        assert_eq!(h.studio.project.meter.place(5.), "2.3.1");
        assert_eq!(h.studio.project.meter.bar_start(3), 7.5);
        assert_eq!(
            h.studio.project.meter.signature_at(0.),
            Signature::new(4, 4)
        );
        h.click("7/8");
        h.click("Remove change");
        assert_eq!(h.studio.project.meter, MeterMap::default());
    }
}

// Lyrics
#[test]
fn rebind_shortcut_rejects_conflicts_and_dispatches_the_new_key() {
    let mut h = Harness::new(1200., 1.);
    h.studio.settings_open = true;
    h.studio.book.page = settings::Page::Shortcuts;
    for _ in 0..4 {
        h.tick(vec![]);
    }
    h.click("Home");
    h.key(Key::Space);
    assert!(h.studio.keys.recording.is_some());
    h.key(Key::F8);
    assert!(h.studio.keys.recording.is_none());
    h.key(Key::Escape);
    h.studio.project.repeat = false;
    h.studio.beat = 8.;
    h.key(Key::Home);
    assert_eq!(h.studio.beat, 8.);
    h.key(Key::F8);
    assert_eq!(h.studio.beat, 0.);
}

#[test]
fn undo_empty_lyric_with_or_without_text_focus() {
    for blur in [false, true] {
        let mut h = Harness::lyrics();
        h.click("Lyric");
        h.tick(vec![]);
        if blur {
            h.ctx.memory_mut(|m| m.stop_text_input());
        }
        let key = |shift| Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                shift,
                ..Modifiers::COMMAND
            },
        };
        h.tick(vec![key(false)]);
        assert!(h.studio.project.cues.is_empty(), "blur={blur}");
        let mut release = key(false);
        if let Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        h.tick(vec![release]);
        h.tick(vec![key(true)]);
        assert_eq!(h.studio.project.cues.len(), 1);
    }
}

#[test]
fn lyrics_accept_multiline_input_and_empty_delete_is_safe() {
    let mut h = Harness::lyrics();
    let clips = h.studio.project.tracks[0].clips.len();
    h.key(Key::Delete);
    assert_eq!(h.studio.project.tracks[0].clips.len(), clips);
    h.studio.beat = 8.5;
    h.click("Lyric");
    h.tick(vec![]);
    h.tick(vec![Event::Text("When the lights".into())]);
    h.key(Key::Enter);
    h.tick(vec![Event::Text("come up".into())]);
    let lyric = &h.studio.project.cues[0];
    assert!(lyric.lyric);
    assert_eq!(lyric.text, "When the lights\ncome up");
    assert_eq!(lyric.start, 8.5);
    h.click("Note");
    h.tick(vec![]);
    h.tick(vec![Event::Text("Bring in keys".into())]);
    assert_eq!(h.studio.project.cues[1].text, "Bring in keys");
    assert!(!h.studio.project.cues[1].lyric);
    assert!(h.studio.project.cues[0].text.ends_with("come up"));
}

// Arrangement ruler, automation and clip menus

#[test]
fn export_selection_opens_on_the_selected_bars() {
    let mut h = Harness::new(1440., 1.);
    h.studio.dock = Dock::Mixer;
    h.studio.selected_range = Some((4., 12.));
    h.tick(vec![]);
    h.click("Selected 2 – 3");
    let tools = Harness::ink(&h.tick(vec![]), "Time selection and song tools").center();
    for _ in 0..4 {
        h.tick(vec![Event::PointerMoved(tools)]);
    }
    h.click("Export selection…");
    h.size = vec2(800., 620.);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    assert!(h.studio.mix.open);
    Harness::ink(&out, "Bars 2 – 3");
    Harness::ink(&out, "Let the ending ring");
    assert!(Harness::ink(&out, "Choose file…").bottom() < 620.);
}

#[test]
fn dragging_the_loop_strip_uses_whole_bars_and_leaves_the_playhead_alone() {
    let mut h = Harness::new(1440., 1.25);
    h.studio.dock = Dock::Mixer;
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let start = Harness::ink(&out, "2").center() + vec2(0., 13.);
    let end = Harness::ink(&out, "4").center() + vec2(0., 13.);
    h.drag(start, end);
    assert_eq!(h.studio.selected_range, Some((4., 16.)));
    assert_eq!(
        (h.studio.project.loop_start, h.studio.project.loop_end),
        (4., 16.)
    );
    assert!(h.studio.project.repeat);
    assert_eq!(h.studio.beat, 0.);
}

#[test]
fn ruler_drag_previews_without_retriggering_then_seeks_once() {
    for (dock, ruler_tick) in [(Dock::Mixer, "2"), (Dock::Editor, "1.2")] {
        let mut h = Harness::new(1440., 1.25);
        h.studio.dock = dock;
        h.studio.playing = true; // no physical device in this input test
        h.tick(vec![]);
        let out = h.tick(vec![]);
        let anchor = Harness::ink(&out, ruler_tick).center();
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.tick(vec![Event::PointerMoved(anchor), press(anchor, true)]);
        let target = anchor + vec2(135., 0.);
        for n in 0..32 {
            let x = if n < 14 { n as f32 * 10. } else { 135. };
            h.tick(vec![Event::PointerMoved(anchor + vec2(x, 0.))]);
            assert_eq!(h.studio.beat, 0., "ruler jumped while dragging");
        }
        let expected = h.studio.cursor_beat();
        assert!(expected > 0., "no preview on {ruler_tick}");
        h.tick(vec![press(target, false)]);
        assert!(h.studio.scrubbing.is_none());
        assert_eq!(h.studio.beat, expected);
        h.studio.beat = 0.;
        h.tick(vec![Event::PointerMoved(anchor), press(anchor, true)]);
        h.tick(vec![Event::PointerMoved(target)]);
        h.key(Key::Escape);
        h.tick(vec![press(target, false)]);
        assert_eq!(h.studio.beat, 0., "Escape must cancel scrubbing");
    }
}

#[test]
fn automation_aligns_to_the_arrangement_and_edits_only_its_points() {
    for (width, scale) in [(1000., 1.), (1000., 1.25), (1440., 2.)] {
        let mut h = Harness::new(width, scale);
        let clips = h.studio.project.tracks[0].clips.clone();
        h.click("Automation");
        let out = h.tick(vec![]);
        let mid = Harness::caps(&out, "Volume");
        let mut right = 0.;
        for label in [
            "Volume", "Pan", "Low pass", "Drive", "Echo", "Space", "1/16", "Bypass",
        ] {
            let ink = Harness::ink(&out, label);
            assert!(ink.left() > right, "{label} overlaps at {scale}");
            assert!(
                (Harness::caps(&out, label) - mid).abs() * scale < 1.1,
                "{label}: {ink:?} vs {mid}"
            );
            right = ink.right();
        }
        let positions: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "3" => {
                    Some(t.galley.mesh_bounds.left() + t.pos.x)
                }
                _ => None,
            })
            .collect();
        assert_eq!(positions.len(), 2);
        assert!((positions[0] - positions[1]).abs() * scale <= 1.);
        let pos = pos2(positions[0] - 6., Harness::ink(&out, "−24.0 dB").center().y);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.tick(vec![Event::PointerMoved(pos), press(pos, true)]);
        h.tick(vec![press(pos, false)]);
        let target = AutomationTarget::Volume;
        let lane = h.studio.project.tracks[0].automation.lane(target).unwrap();
        assert_eq!(lane.points.len(), 2);
        assert_eq!(lane.points[1].beat, 8.);
        assert!((lane.points[1].value + 24.).abs() < 1.);
        let end = pos + vec2(47., 12.);
        h.tick(vec![Event::PointerMoved(pos), press(pos, true)]);
        h.tick(vec![Event::PointerMoved(end)]);
        h.tick(vec![press(end, false)]);
        let lane = h.studio.project.tracks[0].automation.lane(target).unwrap();
        assert_eq!(lane.points.len(), 2);
        assert!(lane.points[1].beat > 8. && lane.points[1].value < -24.);
        h.click("Bypass");
        assert!(
            h.studio.project.tracks[0]
                .automation
                .read(target, 8.)
                .is_none()
        );
        h.key(Key::Delete);
        assert_eq!(
            h.studio.project.tracks[0]
                .automation
                .lane(target)
                .unwrap()
                .points
                .len(),
            1
        );
        assert_eq!(h.studio.project.tracks[0].clips, clips);
        h.studio.perform(Action::Undo).unwrap();
        assert_eq!(
            h.studio.project.tracks[0]
                .automation
                .lane(target)
                .unwrap()
                .points
                .len(),
            2
        );
        h.click("1/16");
        h.click("1/32");
        assert_eq!(h.studio.snap, 0.125_f32.into());
    }
}

#[test]
fn arrangement_pan_and_custom_color() {
    let mut h = Harness::new(1440., 1.);
    h.studio.project = Project::demo();
    h.studio.zoom = 3.;
    h.studio.show_producer = false;
    h.studio.project.tracks[0].name = "Color target".into();
    h.studio.project.tracks[0].clips[0].name = "Pan target".into();
    for _ in 0..3 {
        h.tick(vec![]);
    }
    let original = h.studio.project.clone();
    let pos = Harness::ink(&h.tick(vec![]), "Pan target").center();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Secondary,
        modifiers: Modifiers::NONE,
    };
    h.tick(vec![Event::PointerMoved(pos), button(pos, true)]);
    let end = pos - vec2(86., 0.);
    h.tick(vec![Event::PointerMoved(end)]);
    h.tick(vec![button(end, false)]);
    assert!(
        h.studio.lane.offset > 80.,
        "pan offset {}",
        h.studio.lane.offset
    );
    assert_eq!(original, h.studio.project);
    let target = pos2(80., pos.y);
    h.tick(vec![Event::PointerMoved(target)]);
    h.pointer_click(target, PointerButton::Secondary);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let color = Harness::ink(&out, "Color").center();
    for _ in 0..4 {
        h.tick(vec![Event::PointerMoved(color)]);
    }
    let hex = Harness::ink(&h.tick(vec![]), "Hex").center() + vec2(55., 0.);
    h.click_at(hex);
    h.tick(vec![
        Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        },
        Event::Paste("#1234AF".into()),
    ]);
    h.click("Apply");
    assert_eq!(h.studio.project.tracks[0].tint, Some([18, 52, 175]));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("color.vibe");
    crate::files::save(&h.studio.project, &file).unwrap();
    assert_eq!(
        crate::files::load(&file).unwrap().0.tracks[0].tint,
        Some([18, 52, 175])
    );
    h.tick(vec![Event::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    assert_eq!(h.studio.project.tracks[0].tint, original.tracks[0].tint);
}

#[test]
fn arrangement_secondary_click_actions() {
    let mut h = Harness::new(1440., 1.);
    h.studio.project = Project::demo();
    h.studio.dock = Dock::Mixer;
    h.studio.project.tracks[0].name = "Menu track".into();
    h.studio.project.tracks[0].clips[0].name = "Menu clip".into();
    for (target, caption) in [
        ("Menu clip", "Mute clip"),
        ("Menu track", "Solo"),
        ("2", "Add cue here"),
    ] {
        h.tick(vec![]);
        let out = h.tick(vec![]);
        // The mixer also renders track names. Pick the header in the clip row.
        let y = Harness::ink(&out, "Menu clip").center().y;
        let pos = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == target => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs()))
            .unwrap();
        h.tick(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            h.tick(vec![Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        h.tick(vec![]);
        h.click(caption);
    }
    assert!(h.studio.project.tracks[0].clips[0].muted);
    assert!(h.studio.project.tracks[0].solo);
    assert_eq!(h.studio.project.cues.last().unwrap().text, "Marker");
    assert!(h.studio.history.can_undo());
}

#[test]
fn delete_selected_clips_across_tracks() {
    let mut h = Harness::new(1440., 1.);
    h.studio.project = Project::demo();
    h.studio.select(0, Some(0));
    h.studio.dock = Dock::Editor;
    h.studio.project.tracks[1].clips[0].name = "Second group clip".into();
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let pos = Harness::ink(&out, "Second group clip").center();
    h.tick(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        h.tick(vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::CTRL,
        }]);
    }
    assert_eq!(h.studio.clips_selected.len(), 2);
    let count = |s: &Studio| {
        s.project
            .tracks
            .iter()
            .map(|t| t.clips.len())
            .sum::<usize>()
    };
    let before = count(&h.studio);
    h.key(Key::Delete);
    assert_eq!(count(&h.studio), before - 2);
    h.studio.perform(Action::Undo).unwrap();
    assert_eq!(h.studio.clips_selected.len(), 2);
    h.studio.perform(Action::Redo).unwrap();
    assert_eq!(count(&h.studio), before - 2);
    assert!(h.studio.history.can_undo());
}

// Mixer context menus

#[test]
fn mixer_strip_context_menu_changes_only_its_track() {
    let mut h = Harness::new(1400., 1.);
    let out = h.tick(vec![]);
    let pos = Harness::ink(&out, "Round bass").center();
    let pos = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Round bass" => {
                Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .max_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or(pos);
    h.pointer_click(pos, PointerButton::Secondary);
    h.click("Mute");
    assert!(h.studio.project.tracks[1].mute);
    assert!(!h.studio.project.tracks[0].mute);
    assert!(h.studio.history.can_undo());
}
#[test]
fn knob_context_menu_resets_drive() {
    let mut h = Harness::new(1400., 1.);
    h.studio.project.tracks[0].drive = 0.6;
    let pos = Harness::ink(&h.tick(vec![]), "Drive").center();
    h.pointer_click(pos, PointerButton::Secondary);
    h.click("Reset to default");
    assert_eq!(h.studio.project.tracks[0].drive, 0.);
    assert!(h.studio.history.can_undo());
}

// Piano roll

#[test]
fn note_context_menu_transposes_without_erasing() {
    let mut h = Harness::piano_roll([60, 58, 55]);
    let out = h.tick(vec![]);
    let pitch = crate::model::pitch_name(60);
    let pos = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == pitch => {
                Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    h.studio.note = Some(1);
    h.studio.notes_selected.extend([0, 1]);
    h.pointer_click(pos, PointerButton::Secondary);
    h.click("Transpose +1 semitone");
    assert_eq!(
        h.studio
            .selected()
            .unwrap()
            .notes
            .iter()
            .map(|n| n.pitch)
            .collect::<Vec<_>>(),
        [61, 59, 55]
    );
    assert!(h.studio.history.can_undo());
}

#[test]
fn roll_marquee_toggle_move_and_tool() {
    let mut h = Harness::piano_roll([60, 58, 56]);
    let key = h.studio.project.key.clone();
    let out = h.tick(vec![]);
    let at = |pitch| {
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == crate::model::pitch_name_in(pitch, &key) => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap()
    };
    let a = at(60);
    let b = at(58);
    h.drag(a - vec2(3., (b.y - a.y) * 0.5), b + vec2(7., 2.));
    assert_eq!(h.studio.notes_selected.len(), 2);
    for expected in [1, 2] {
        for pressed in [true, false] {
            h.tick(vec![
                Event::PointerMoved(b),
                Event::PointerButton {
                    pos: b,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::CTRL,
                },
            ]);
        }
        assert_eq!(h.studio.notes_selected.len(), expected);
    }
    h.drag(a, a - vec2(0., b.y - a.y));
    let notes = &h.studio.selected().unwrap().notes;
    assert_eq!(
        [notes[0].pitch, notes[1].pitch, notes[2].pitch],
        [62, 60, 56]
    );
    h.key(Key::ArrowDown);
    assert_eq!(h.studio.selected().unwrap().notes[1].pitch, 59);
    h.click("Tools");
    h.click("Invert pitch");
    let notes = &h.studio.selected().unwrap().notes;
    assert_eq!(
        [notes[0].pitch, notes[1].pitch, notes[2].pitch],
        [59, 61, 56]
    );
    assert!(h.studio.history.can_undo());
}

// Autocomplete

impl Harness {
    fn wait_for_ghost(&mut self) {
        // Suggestions arrive from a worker thread after a short debounce.
        // Shared CI runners can take far longer than a desktop.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            let out = self.tick(vec![]);
            if out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Tab to accept"))
            {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no visible autocomplete hint");
    }
    fn drum_edit(enabled: bool) -> Self {
        let mut h = Harness::new(1320., 1.);
        let mut prefs = h.studio.producer.studio_prefs();
        prefs.autocomplete[0] = enabled;
        h.studio.producer.set_studio_prefs(prefs);
        let mut t = Track::new("Kit", Sound::Drums);
        let mut c = Clip::new("Test", 0., 8.);
        for b in [1., 2., 3.] {
            c.add(36, b, 0.25, 0.8)
        }
        t.clips.push(c);
        h.studio.project.tracks = vec![t];
        h.studio.select(0, Some(0));
        h.studio.dock = Dock::Editor;
        h.studio.panes.collapsed = false;
        h.studio.show_producer = false;
        h.tick(vec![]);
        let kick = Self::ink(&h.tick(vec![]), "Kick");
        let left = kick.left() + 70.;
        h.click_at(pos2(left + (h.size.x - left) * 0.53, kick.center().y));
        assert_eq!(h.studio.selected().unwrap().notes.len(), 4);
        h
    }
}

#[test]
fn autocomplete_drum_tab_is_one_undo_step() {
    let mut h = Harness::drum_edit(true);
    let before = h.studio.project.clone();
    h.wait_for_ghost();
    assert_eq!(h.studio.project, before);
    h.key(Key::Tab);
    assert!(h.studio.selected().unwrap().notes.len() > 4);
    let s = h.studio.selection();
    h.studio
        .history
        .step(&mut h.studio.project, s, false)
        .unwrap();
    assert_eq!(h.studio.project, before);
}
#[test]
fn autocomplete_escape_and_disabled_drums() {
    for enabled in [true, false] {
        let mut h = Harness::drum_edit(enabled);
        if enabled {
            h.wait_for_ghost();
            h.key(Key::Escape)
        }
        for _ in 0..8 {
            h.tick(vec![]);
        }
        assert!(!h.studio.ghost.active());
        assert_eq!(h.studio.selected().unwrap().notes.len(), 4);
    }
}
#[test]
fn autocomplete_lyric_tab() {
    let mut h = Harness::lyrics();
    h.click("Lyric");
    h.tick(vec![]);
    h.tick(vec![Event::Text(
        "Follow the light\nInto the night\nFol".into(),
    )]);
    h.wait_for_ghost();
    h.key(Key::Tab);
    assert!(
        h.studio.project.cues[0]
            .text
            .ends_with("\nFollow the light")
    );
}

#[test]
fn autocomplete_partial_bar_then_escape() {
    let mut h = Harness::drum_edit(true);
    h.wait_for_ghost();
    h.tick(vec![Event::Key {
        key: Key::ArrowRight,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: super::ghost::PART,
    }]);
    // The rest of this bar's kick lane, and nothing from the bars after it.
    let bar = h.studio.selected().unwrap().notes.clone();
    assert_eq!(bar.len(), 7);
    assert!(bar.iter().all(|n| n.start < 8.));
    h.wait_for_ghost();
    h.key(Key::Escape);
    assert_eq!(h.studio.selected().unwrap().notes, bar);
    assert!(!h.studio.ghost.active());
}

// History

#[test]
fn history_shortcut_preview_restore_and_undo() {
    let mut h = Harness::new(1320., 1.);
    let before = h.studio.project.clone();
    h.studio.project.bpm = 143.;
    h.studio
        .history
        .versions
        .edit(&before, &h.studio.project, None);
    let (key, modifiers) = shortcuts::Command::History.default_keys();
    h.tick(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }]);
    assert!(h.studio.history.versions.open);
    crate::versions::drain();
    h.tick(vec![]);
    Harness::ink(&h.tick(vec![]), "History");
    h.click("Starting point");
    assert!(h.studio.history.versions.selected.is_some());
    h.tick(vec![]);
    assert_eq!(h.studio.project.bpm, 143.);
    h.click("Restore");
    crate::versions::drain();
    h.tick(vec![]);
    assert_eq!(h.studio.project, before);
    h.studio.perform(Action::Undo).unwrap();
    assert_eq!(h.studio.project.bpm, 143.);
}

#[test]
fn history_reverts_one_track_and_preserves_later_edits() {
    let mut h = Harness::new(1320., 1.);
    let original = h.studio.project.clone();
    let mut both = original.clone();
    both.tracks[0].volume_db = -12.;
    both.tracks[1].pan = 0.43;
    let mut later = both.clone();
    later.tracks[1].volume_db = -19.;
    let timeline = &mut h.studio.history.versions;
    timeline.edit(&original, &both, None);
    timeline.flush();
    timeline.edit(&both, &later, None);
    timeline.flush();
    h.studio.project = later.clone();
    crate::versions::drain();
    h.tick(vec![]);
    let timeline = &mut h.studio.history.versions;
    let hash = timeline.rows[1].0.clone();
    timeline.inspect(hash.clone(), &later, true);
    crate::versions::drain();
    h.tick(vec![]);
    let timeline = &mut h.studio.history.versions;
    let change = timeline
        .parts
        .as_ref()
        .unwrap()
        .1
        .0
        .iter()
        .find(|c| c.track == Some(original.tracks[0].id.0))
        .unwrap();
    timeline.checked.insert(change.key.clone());
    h.click("Revert selected");
    crate::versions::drain();
    h.tick(vec![]);
    let mut expected = later.clone();
    expected.tracks[0].volume_db = original.tracks[0].volume_db;
    assert_eq!(h.studio.project, expected);
    h.studio.perform(Action::Undo).unwrap();
    assert_eq!(h.studio.project, later);
}

#[test]
fn lyric_lane_drag_tap_and_stage() {
    let mut h = Harness::lyrics();
    h.studio.show_producer = false;
    let mut c = Cue::new(4., "hold steady", true);
    crate::editor::cues::spread(&mut c, 8., 0.25);
    h.studio.project.cues.push(c);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let center = Harness::ink(&out, "hold").center();
    h.drag(center, center + vec2(50., 0.));
    assert!(h.studio.project.cues[0].words[0].start > 0.);
    h.click("Tap along");
    h.studio.beat = 5.;
    h.key(Key::Space);
    assert_eq!(h.studio.project.cues[0].start, 5.);
    assert!(!h.studio.playing);
    h.key(Key::Backspace);
    assert_eq!(h.studio.project.cues[0].start, 4.);
    h.key(Key::Escape);
    h.tick(vec![]);
    h.key(Key::L);
    assert!(h.studio.prompt.open);
    h.tick(vec![]);
    h.click_at(pos2(h.size.x * 0.5 + 94., h.size.y - 45.));
    assert!(h.studio.recording.open);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    Harness::ink(&out, "Back to studio");
    Harness::ink(&out, "Record audio");
    h.click("Cancel");
    assert!(!h.studio.recording.open && h.studio.prompt.open);
    h.click("Back to studio");
    assert!(!h.studio.prompt.open);
    h.key(Key::L);
    h.key(Key::Escape);
    assert!(!h.studio.prompt.open);
}
#[test]
fn an_edit_out_of_view_offers_the_way_there_and_never_scrolls_by_itself() {
    let mut h = Harness::new(1000., 1.25);
    h.studio.zoom = 8.;
    h.tick(vec![]);
    let edit = |h: &mut Harness, change: fn(&mut Project)| {
        let old = h.studio.project.clone();
        change(&mut h.studio.project);
        h.studio.glow.follow(&old, &h.studio.project);
        h.tick(vec![]);
        h.tick(vec![])
    };
    let shows = |out: &FullOutput, name: &str| {
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == name))
    };
    // In view already, so there is nothing to offer.
    let out = edit(&mut h, |p| p.tracks[0].clips[0].notes[0].pitch += 1);
    assert!(!shows(&out, "Go to edit · Velvet keys · bar 1"));
    let label = "Go to edit · Velvet keys · bar 7";
    let out = edit(&mut h, |p| p.tracks[0].clips[3].notes[0].pitch += 1);
    assert!(shows(&out, label) && h.studio.lane.offset == 0.);
    h.click(label);
    let out = h.tick(vec![]);
    assert!(!shows(&out, label) && h.studio.lane.offset > 0.);
}

// Rack

#[test]
fn a_stroke_across_the_rack_writes_steps_as_one_undo() {
    for (width, scale) in [(1000., 1.25), (1440., 1.)] {
        let mut h = Harness::new(width, scale);
        h.size.y = 800.;
        h.studio.dock = Dock::Rack;
        h.studio.beat = 0.;
        h.tick(vec![]);
        let out = h.tick(vec![]);
        let kick = Harness::ink(&out, "Kick");
        let i = h
            .studio
            .project
            .tracks
            .iter()
            .position(|t| t.sound == Sound::Drums)
            .unwrap();
        let hits = |h: &Harness| -> Vec<bool> {
            (0..16)
                .map(|k| {
                    let t = &h.studio.project.tracks[i];
                    crate::edit::rack_step(t, 36, k as f32 * 0.25, 0.25).is_some()
                })
                .collect()
        };
        let before = hits(&h);
        // Steps start to the right of the names and the mute key.
        let y = kick.center().y;
        let start = pos2(kick.left() + 122., y);
        h.drag(start, start + vec2(1., 0.));
        h.tick(vec![]);
        let after = hits(&h);
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 1, "{kick:?} at {width}: {before:?} {after:?}");
        assert_eq!(h.studio.track, i);
        h.studio.project.validate().unwrap();
        h.studio.queue(Action::Undo);
        h.tick(vec![]);
        h.tick(vec![]);
        assert_eq!(hits(&h), before);
    }
}

#[test]
fn clips_move_and_resize_with_the_pointer() {
    let mut h = Harness::new(1440., 1.);
    h.studio.project = Project::demo();
    h.studio.snap = 1_f32.into();
    let first = &mut h.studio.project.tracks[1].clips[0];
    first.name = "Dragged clip".into();
    first.start = 0.;
    first.length = 8.;
    h.studio.project.tracks[1].clips.truncate(1);
    let clip = |h: &Harness| {
        let c = &h.studio.project.tracks[1].clips[0];
        (c.start, c.length)
    };
    let title = |h: &mut Harness| Harness::ink(&h.tick(vec![]), "Dragged clip");
    h.tick(vec![]);
    let from = title(&mut h);
    h.studio.project.tracks[1].clips[0].start = 8.;
    let to = title(&mut h);
    let beat = (to.left() - from.left()) / 8.;
    let left = to.left() - 8.;
    // Move by its title, then pull each edge.
    h.drag(to.center(), to.center() + vec2(beat * 4., 0.));
    assert_eq!(clip(&h), (12., 8.));
    let y = to.center().y;
    let right = pos2(left + beat * 12. + 1., y);
    h.drag(right, right + vec2(beat * 4., 0.));
    assert_eq!(clip(&h), (12., 12.));
    let start = pos2(left + beat * 4. + 6., y);
    h.drag(start, start + vec2(beat * 2., 0.));
    assert_eq!(clip(&h), (14., 10.));
}

impl Harness {
    /// The centre of each visible place that shows this text.
    fn spots(out: &FullOutput, caption: &str) -> Vec<Pos2> {
        out.shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == caption => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .collect()
    }
    fn pick(&mut self, pos: Pos2, modifiers: Modifiers) {
        self.tick(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.tick(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            }]);
        }
        self.tick(vec![]);
    }
}

#[test]
fn ctrl_and_shift_pick_several_tracks_everywhere() {
    for dock in [Dock::Editor, Dock::Mixer, Dock::Rack] {
        let mut h = Harness::new(1440., 1.);
        h.studio.project = Project::demo();
        h.studio.select(0, Some(0));
        h.studio.dock = dock;
        for (i, t) in h.studio.project.tracks.iter_mut().take(3).enumerate() {
            t.name = format!("Pick {i}");
            t.volume_db = -10. - i as f32;
        }
        h.tick(vec![]);
        let out = h.tick(vec![]);
        // The dock lies under the arrangement and repeats the names.
        let spot = |n: usize| {
            let mut all = Harness::spots(&out, &format!("Pick {n}"));
            all.sort_by(|a, b| a.y.total_cmp(&b.y));
            match dock {
                Dock::Editor => all[0],
                // A kit names every row, and the last may be scrolled away.
                Dock::Rack => all[1],
                _ => *all.last().unwrap(),
            }
        };
        h.pick(spot(2), Modifiers::CTRL);
        assert_eq!(h.studio.tracks_with(0), [0, 2]);
        h.pick(spot(2), Modifiers::CTRL);
        assert_eq!(h.studio.tracks_with(0), [0]);
        h.pick(spot(2), Modifiers::SHIFT);
        assert_eq!(h.studio.tracks_with(1), [0, 1, 2]);
        let before = crate::editor::selection::Mix::of(&h.studio.project.tracks[0]);
        h.studio.project.tracks[0].volume_db += 3.;
        h.studio.project.tracks[0].mute = true;
        h.studio.share_mix(0, before);
        for (i, t) in h.studio.project.tracks.iter().take(3).enumerate() {
            assert!(t.mute && t.volume_db == -7. - i as f32);
        }
        let count = h.studio.project.tracks.len();
        h.key(Key::Delete);
        assert_eq!(h.studio.project.tracks.len(), count - 3);
        h.pick(spot(0), Modifiers::NONE);
        assert!(h.studio.tracks_selected.is_empty());
    }
}

#[test]
fn a_slipping_ctrl_click_still_adds_a_clip() {
    let mut h = Harness::new(1440., 1.);
    h.studio.project = Project::demo();
    h.studio.select(0, Some(0));
    h.studio.dock = Dock::Editor;
    h.studio.project.tracks[1].clips[0].name = "Second group clip".into();
    h.tick(vec![]);
    let pos = Harness::ink(&h.tick(vec![]), "Second group clip").center();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::CTRL,
    };
    let hold = |e| {
        vec![
            e,
            Event::Key {
                key: Key::F20,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::CTRL,
            },
        ]
    };
    let old = h.studio.project.tracks[1].clips.clone();
    h.tick(vec![Event::PointerMoved(pos)]);
    h.tick(vec![button(pos, true)]);
    h.tick(hold(Event::PointerMoved(pos + vec2(7., 0.))));
    h.tick(vec![button(pos + vec2(7., 0.), false)]);
    assert_eq!(h.studio.clips_selected.len(), 2);
    assert!(h.studio.project.tracks[1].clips == old);
}

#[test]
fn several_lyrics_and_points_go_together() {
    let mut h = Harness::lyrics();
    for (i, text) in ["One", "Two", "Three", "Four"].into_iter().enumerate() {
        h.studio
            .project
            .cues
            .push(Cue::new(i as f32 * 4., text, false));
    }
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let row = |text| {
        (Harness::spots(&out, text).into_iter())
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap()
    };
    h.pick(row("Two"), Modifiers::NONE);
    assert_eq!(h.studio.selected_cue, 1);
    h.pick(row("Four"), Modifiers::CTRL);
    assert_eq!(h.studio.selected_cue, 3);
    assert_eq!(h.studio.cues_with(1), [3, 1]);
    h.key(Key::Delete);
    let left: Vec<_> = h.studio.project.cues.iter().map(|c| &*c.text).collect();
    assert_eq!(left, ["One", "Three"]);
}

#[test]
fn timelines_follow_the_song_until_scrolled_away() {
    use crate::editor::FollowMode;
    let mut h = Harness::new(1440., 1.);
    h.studio.project = Project::demo();
    h.studio.zoom = 6.;
    h.tick(vec![]);
    h.studio.playing = true;
    let go = |h: &mut Harness, beat: f32| {
        // Without a sound device the transport may stop by itself.
        h.studio.playing = true;
        h.studio.beat = beat;
        h.tick(vec![]);
        h.studio.lane.offset
    };
    assert_eq!(go(&mut h, 0.), 0.);
    let there = go(&mut h, 20.);
    let on = go(&mut h, 21.);
    let beat = go(&mut h, 22.) - on;
    assert!(there > 0., "the view stayed behind");
    // Offsets snap to whole physical pixels so clips and text never shimmer.
    assert_eq!(there, there.round());
    assert_eq!(on, on.round());
    assert!(beat > 1. && (on - there - beat).abs() <= 1.01, "it glides");
    assert!(
        (there - go(&mut h, 20.)).abs() < 0.01,
        "the middle is exact"
    );
    h.studio.zoom = 8.;
    assert!(go(&mut h, 20.) > there, "zooming keeps the lock");
    h.studio.zoom = 6.;
    assert!((go(&mut h, 20.) - there).abs() < 0.01);
    // Closing a floating panel over the arrangement never breaks follow.
    h.studio.floating.master.open = true;
    h.studio.playing = true;
    h.studio.beat = 21.;
    h.tick(vec![]);
    h.studio.floating.master.open = false;
    assert!(go(&mut h, 22.) > on, "closing a panel keeps follow locked");
    assert_eq!(go(&mut h, 0.), 0., "a loop goes back");
    h.studio.lane.offset = 900.;
    go(&mut h, 0.1);
    assert_eq!(go(&mut h, 0.2), 900., "scrolling away lets go");
    let gone = there + 40.;
    h.studio.lane.offset = gone;
    assert_eq!(go(&mut h, 20.), gone, "still let go");
    assert!(go(&mut h, 24.) > gone, "reaching the middle locks again");

    // Page mode keeps the view still until the playhead leaves it, then turns.
    h.studio.follow_mode = FollowMode::Page;
    h.studio.lane.offset = 0.;
    assert_eq!(go(&mut h, 0.), 0.);
    let turned = go(&mut h, 20.);
    assert!(turned > 0., "page mode turns when playhead leaves");
    assert_eq!(go(&mut h, 20.1), turned, "page mode does not creep");
    assert!(go(&mut h, 0.) < turned, "page mode follows a loop back");

    h.studio.follow = false;
    h.studio.lane.offset = 0.;
    go(&mut h, 0.);
    assert_eq!(go(&mut h, 20.), 0.);
}

#[test]
fn right_click_track_rename_text_box_stays_open_on_click() {
    let mut h = Harness::new(1440., 1.);
    h.studio.project = Project::demo();
    h.studio.dock = Dock::Editor;
    h.studio.project.tracks[0].name = "Rename target".into();
    h.studio.project.tracks[0].clips[0].name = "Rename row clip".into();
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let y = Harness::ink(&out, "Rename row clip").center().y;
    let track = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Rename target" => {
                Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs()))
        .expect("track header should be visible");
    h.tick(vec![Event::PointerMoved(track)]);
    h.pointer_click(track, PointerButton::Secondary);
    let out = h.tick(vec![]);
    let rename = Harness::ink(&out, "Rename…").center();
    // Hover over Rename… to open its submenu.
    for _ in 0..4 {
        h.tick(vec![Event::PointerMoved(rename)]);
    }
    let out = h.tick(vec![]);
    // Find the text box inside the submenu (to the right of Rename…, on the same row).
    let box_pos = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Rename target" => {
                let r = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                (r.left() > rename.x + 20. && (r.center().y - rename.y).abs() < 24.)
                    .then(|| r.center())
            }
            _ => None,
        })
        .next()
        .expect("Rename submenu text box should be visible");
    // Clicking into the text box must NOT close the submenu.
    h.click_at(box_pos);
    let out = h.tick(vec![]);
    let still_open = out.shapes.iter().any(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == "Rename target" => {
            let r = t.galley.mesh_bounds.translate(t.pos.to_vec2());
            r.left() > rename.x + 20. && (r.center().y - rename.y).abs() < 24.
        }
        _ => false,
    });
    assert!(still_open, "Clicking into Rename text box closed the menu");
    h.tick(vec![Event::Text(" Warm".into())]);
    h.tick(vec![]);
    assert!(
        h.studio.project.tracks[0].name.contains("Warm"),
        "Track name should update while typing: {:?}",
        h.studio.project.tracks[0].name
    );
}

#[test]
fn the_sheet_music_pages_empty_when_the_last_part_goes_off() {
    let mut h = Harness::new(1440., 1.);
    let mut c = Clip::new("Line", 0., 4.);
    c.add(60, 0., 1., 0.8);
    let track = &mut h.studio.project.tracks[0];
    (track.name, track.clips) = ("Lead line".into(), vec![c].into());
    h.studio.project.tracks.truncate(1);
    let ctx = h.ctx.clone();
    h.studio.open_score(&ctx);
    h.tick(vec![]);
    h.click("Title & paper");
    h.click("Parts");
    let out = h.tick(vec![]);
    let mut row = out.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == "Lead line" => Some(t.visual_bounding_rect()),
        _ => None,
    });
    // The switch is left of the name in the list of parts.
    let row = row.rfind(|r| (70. ..100.).contains(&r.left()));
    let row = row.expect("the part in the list");
    let music = |out: &FullOutput| {
        let clef = |t: &str| t.starts_with(|c| ('\u{e050}'..='\u{e0ff}').contains(&c));
        let text =
            |s: &epaint::ClippedShape| matches!(&s.shape, Shape::Text(t) if clef(t.galley.text()));
        out.shapes.iter().any(text)
    };
    assert!(music(&out));
    h.click_at(pos2(row.left() - 35., row.center().y));
    assert!(!music(&h.tick(vec![])));
}

#[test]
fn a_title_for_the_sheet_music_stays_with_the_song_and_can_be_undone() {
    let mut h = Harness::new(1440., 1.);
    let ctx = h.ctx.clone();
    h.studio.open_score(&ctx);
    h.tick(vec![]);
    h.click("Title & paper");
    let out = h.tick(vec![]);
    // The box shows the name of the song until it has a title of its own.
    let label = Harness::ink(&out, "Title");
    h.click_at(pos2(label.left() + 130., label.center().y));
    h.tick(vec![Event::Text("Lento".into())]);
    let saved = |h: &Harness| {
        let all = h.studio.project.extensions.as_ref()?;
        Some(all.get("sheet")?.get("title")?.as_str()?.to_owned())
    };
    assert_eq!(saved(&h).as_deref(), Some("Lento"));
    h.click("Parts");
    h.tick(vec![]);
    h.studio.queue(Action::Undo);
    h.tick(vec![]);
    assert_eq!(saved(&h), None);
}

#[cfg(windows)]
#[test]
fn a_panel_over_the_top_bar_keeps_its_clicks() {
    let mut h = Harness::new(1440., 1.);
    let ctx = h.ctx.clone();
    h.studio.floating.lyrics.open = true;
    h.tick(vec![]);
    let title = Harness::ink(&h.tick(vec![]), "Paste lyrics").center();
    h.drag(title, pos2(title.x - 90., 22.));
    for _ in 0..2 {
        h.tick(vec![]);
    }
    let out = h.tick(vec![]);
    let title = Harness::ink(&out, "Paste lyrics").center();
    assert!(title.y < 60., "the panel is not over the bar: {title:?}");
    let floating = ctx.layer_id_at(title).unwrap();
    assert_eq!(floating.order, Order::Middle);
    for x in 0..1440 {
        let p = pos2(x as f32, 30.);
        let native = windows_frame::owns(p);
        assert!(!native || ctx.layer_id_at(p) != Some(floating), "{p:?}");
    }
}
