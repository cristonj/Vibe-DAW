use super::*;
use eframe::App;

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
        let studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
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
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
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
    fn click(&mut self, caption: &str) -> FullOutput {
        let pos = Self::ink(&self.tick(vec![]), caption).center();
        for pressed in [true, false] {
            self.tick(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.tick(vec![])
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
            let padding = if caption == "Projects" { 211. } else { 137. };
            let pos = title.center() + vec2(padding, 0.);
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

#[test]
fn transport_ink_and_popups_fit_at_desktop_scales() {
    for (width, scale) in [(1000., 1.), (1000., 1.25), (1160., 1.5), (1440., 2.)] {
        let mut h = Harness::new(width, scale);
        let out = h.tick(vec![]);
        let mut end = 0.;
        for label in [
            "File",
            "Afterglow",
            "001.1.1",
            "96.0",
            "BPM",
            "4/4",
            "Save",
            "Export",
        ] {
            let r = Harness::ink(&out, label);
            assert!(
                r.left() > end && r.right() < width,
                "{label} overlaps at {scale}x"
            );
            assert!(
                (r.center().y - 30.).abs() * scale <= 2.1,
                "{label} {r:?} at {scale}x"
            );
            end = r.right();
        }
        for (button, last) in [("File", "Open demo"), ("Export", "MIDI · All notes")] {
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
fn lyrics_accept_multiline_input_and_empty_delete_is_safe() {
    let mut h = Harness::new(1000., 1.25);
    h.studio.dock = Dock::Cues;
    h.studio.project.cues.clear();
    h.tick(vec![]);
    h.tick(vec![]);
    let clips = h.studio.project.tracks[0].clips.len();
    h.key(Key::Delete);
    assert_eq!(h.studio.project.tracks[0].clips.len(), clips);
    h.studio.beat = 8.5;
    h.click("+  Lyric");
    h.tick(vec![]);
    h.tick(vec![Event::Text("When the lights".into())]);
    h.key(Key::Enter);
    h.tick(vec![Event::Text("come up".into())]);
    let lyric = &h.studio.project.cues[0];
    assert!(lyric.lyric);
    assert_eq!(lyric.text, "When the lights\ncome up");
    assert_eq!(lyric.start, 8.5);
    h.click("+  Note");
    h.tick(vec![]);
    h.tick(vec![Event::Text("Bring in keys".into())]);
    assert_eq!(h.studio.project.cues[1].text, "Bring in keys");
    assert!(!h.studio.project.cues[1].lyric);
    assert!(h.studio.project.cues[0].text.ends_with("come up"));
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
