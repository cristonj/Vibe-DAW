//! Drive the scheduler and keys without a window or worker timing.
use super::*;
use eframe::App;

struct Desk {
    ctx: Context,
    studio: Studio,
    frame: eframe::Frame,
    size: Vec2,
    shapes: Vec<epaint::ClippedShape>,
}

impl Desk {
    fn new() -> Self {
        let ctx = Context::default();
        let mut studio = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        studio.show_producer = false;
        studio.panes.collapsed = false;
        let mut d = Self {
            ctx,
            studio,
            frame: eframe::Frame::_new_kittest(),
            size: vec2(1500., 900.),
            shapes: vec![],
        };
        d.idle(3);
        d
    }
    fn tick(&mut self, events: Vec<Event>, modifiers: Modifiers) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            modifiers,
            events,
            ..Default::default()
        };
        let (studio, frame) = (&mut self.studio, &mut self.frame);
        let out = self.ctx.run(raw, |ctx| studio.update(ctx, frame));
        self.shapes = out.shapes;
    }
    fn idle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.tick(vec![], Modifiers::NONE);
        }
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.tick(
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        );
        self.tick(vec![], Modifiers::NONE);
    }
    /// Frames until the worker has answered and the preview is on screen.
    fn settle(&mut self) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            self.idle(1);
            match &self.studio.ghost.preview {
                Some(v) if v.ideas.is_empty() => std::thread::sleep(Duration::from_millis(2)),
                Some(_) => {
                    self.idle(2);
                    return self.studio.ghost.visible.get();
                }
                None => return false,
            }
        }
        false
    }
    /// A two-bar chord idea at the start of an eight-bar clip.
    fn chords() -> Self {
        let mut d = Self::new();
        let mut t = Track::new("Keys", Sound::Keys);
        let mut c = Clip::new("Idea", 0., 32.);
        for (b, chord) in [[53, 56, 60], [49, 53, 56]].iter().enumerate() {
            for &pitch in chord {
                c.add(pitch, b as f32 * 4., 3.5, 0.7);
            }
        }
        t.clips.push(c);
        d.studio.project.tracks = vec![t];
        d.studio.select(0, Some(0));
        d.studio.dock = Dock::Editor;
        d.idle(2);
        d
    }
    fn len(&self) -> usize {
        self.studio.selected().unwrap().notes.len()
    }
    fn last(&self) -> f32 {
        let notes = &self.studio.selected().unwrap().notes;
        notes.iter().map(|n| n.start).fold(0., f32::max)
    }
}

const CTRL: Modifiers = Modifiers::CTRL;

/// Shapes in painting order, each with the area it may paint in.
fn flatten(shape: &Shape, clip: Rect, out: &mut Vec<(Rect, Shape)>) {
    if let Shape::Vec(list) = shape {
        for s in list {
            flatten(s, clip, out);
        }
    } else {
        out.push((clip, shape.clone()));
    }
}

impl Desk {
    /// Lyrics open with the caret at the end of the third line, in a window of
    /// this size with the tray at this height.
    fn lyrics(size: Vec2, tray: f32) -> Self {
        let mut d = Self::new();
        d.size = size;
        d.studio.project.cues = vec![
            Cue::new(0., "Leave the last light on", true),
            Cue::new(8., "I’m two streets from the door", true),
            Cue::new(16., "Every window ", true),
        ]
        .into();
        d.studio.selected_cue = 2;
        d.studio.dock = Dock::Cues;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(size.x, tray));
        let key = Id::new(("dock", d.studio.workspace.id, false));
        d.ctx
            .data_mut(|m| m.insert_persisted(key, egui::containers::panel::PanelState { rect }));
        d.idle(2);
        let field = d.ctx.data(|m| m.get_temp::<Id>(Id::new("song text focus")));
        d.ctx.memory_mut(|m| m.request_focus(field.unwrap()));
        d.idle(2);
        d.key(Key::Space, CTRL);
        assert!(d.settle());
        d
    }
    /// Show this ending and these following lines.
    fn propose(&mut self, ending: &str, next: &[&str]) {
        let v = self.studio.ghost.preview.as_mut().unwrap();
        let cue = |(i, t): (usize, &&str)| Cue::new(24. + 8. * i as f32, *t, true);
        v.ideas = vec![Suggestion {
            title: "Next lines".into(),
            text: vec![(2, ending.into())],
            cues: next.iter().enumerate().map(cue).collect(),
            ..Default::default()
        }];
        v.index = 0;
        self.idle(3);
        assert!(self.studio.ghost.active());
    }
    /// Some copy of the text is whole, on screen and under nothing opaque.
    fn readable(&self, words: &str) -> bool {
        let mut all = vec![];
        for s in &self.shapes {
            flatten(&s.shape, s.clip_rect, &mut all);
        }
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        all.iter().enumerate().any(|(i, (clip, shape))| {
            let Shape::Text(t) = shape else { return false };
            let ink = shape.visual_bounding_rect();
            t.galley.text() == words
                && !t.galley.elided
                && clip.intersect(screen).expand(0.5).contains_rect(ink)
                && !all[i + 1..].iter().any(|(clip, over)| {
                    matches!(over, Shape::Rect(r) if r.fill.is_opaque()
                        && r.rect.intersect(*clip).shrink(0.5).intersects(ink))
                })
        })
    }
}

#[test]
fn every_proposed_lyric_line_is_readable_in_any_tray() {
    let short = [
        "The wires hum against the sky",
        "I count the hours by the moon",
        "The morning always comes too soon",
    ];
    let long = [
        "I walked along the river till the streetlights all went out and every house was sleeping but the one you left behind",
        "And somebody was singing through a window on the corner in a voice I would have sworn was yours if I had closed my eyes",
        "So leave the radio playing and the kettle on the stove for me, I’m coming home the long way with the morning at my back",
    ];
    for size in [vec2(1500., 900.), vec2(1000., 680.), vec2(800., 620.)] {
        for tray in [244., 420.] {
            let mut d = Desk::lyrics(size, tray);
            for next in [&short, &long] {
                d.propose("waved goodbye", next);
                for line in next {
                    assert!(d.readable(line), "{size} tray {tray}: {line}");
                }
                // The controls stay usable beside them.
                let pill = d.studio.ghost.pill.unwrap();
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(pill));
            }
        }
    }
}

#[test]
fn an_ending_too_long_for_the_field_is_spelled_out() {
    let mut d = Desk::lyrics(vec2(800., 620.), 244.);
    let ending = "kept a little of the light we left inside it for the winter and the years that came along behind";
    d.propose(ending, &["The wires hum against the sky"]);
    assert!(d.readable(&format!("Every window {ending}")));
    assert!(d.readable("The wires hum against the sky"));
    // Taking one word leaves the rest on show.
    d.key(Key::ArrowRight, CTRL);
    d.idle(3);
    assert!(d.readable("The wires hum against the sky"));
}

#[test]
fn ctrl_right_takes_bars_and_each_is_one_undo() {
    let mut d = Desk::chords();
    d.key(Key::Space, CTRL);
    assert!(d.settle());
    let before = d.studio.project.clone();
    d.key(Key::ArrowRight, CTRL);
    assert_eq!((d.len(), d.last()), (9, 8.));
    assert!(d.settle());
    d.key(Key::ArrowRight, CTRL);
    assert_eq!((d.len(), d.last()), (12, 12.));
    for _ in 0..2 {
        let s = d.studio.selection();
        d.studio
            .history
            .step(&mut d.studio.project, s, false)
            .unwrap();
    }
    assert_eq!(d.studio.project, before);
}

#[test]
fn navigation_and_playback_never_start_a_preview() {
    let mut d = Desk::chords();
    d.studio.select(0, Some(0));
    d.studio.seek(8.);
    d.idle(4);
    assert!(!d.studio.ghost.active());
    d.studio.playing = true;
    d.studio.play();
    d.idle(4);
    assert!(!d.studio.ghost.active());
}

#[test]
fn preview_survives_view_inspection_and_clears_on_escape_or_new_song() {
    // Switching docks or inspecting another track keeps the preview alive.
    let mut d = Desk::chords();
    d.key(Key::Space, CTRL);
    assert!(d.settle());
    let before = d.studio.project.clone();
    d.studio.dock = Dock::Mixer;
    d.idle(2);
    assert!(d.studio.ghost.active());
    d.studio.select(0, None);
    d.idle(2);
    assert!(d.studio.ghost.active());
    assert_eq!(d.studio.project, before);

    // Alt+] cycles through multiple ranked alternatives when available.
    let (_, total) = d.studio.ghost.count();
    if total > 1 {
        d.key(Key::CloseBracket, Modifiers::ALT);
        d.idle(1);
        assert_eq!(d.studio.ghost.count().0, 1);
    }

    // Escape or switching to another song tab clears the preview.
    for step in 0..2 {
        let mut d = Desk::chords();
        d.key(Key::Space, CTRL);
        assert!(d.settle());
        let before = d.studio.project.clone();
        match step {
            0 => d.key(Key::Escape, Modifiers::NONE),
            _ => d.studio.workspace_action(Action::New),
        }
        d.idle(3);
        assert!(!d.studio.ghost.active(), "step {step}");
        if step == 0 {
            assert_eq!(d.studio.project, before);
        }
    }
}

#[test]
fn switched_off_means_off_even_when_asked() {
    let mut d = Desk::chords();
    let mut prefs = d.studio.producer.studio_prefs();
    prefs.autocomplete = [false; 4];
    d.studio.producer.set_studio_prefs(prefs);
    d.studio.ghost.roll(4., Some(49), false);
    d.idle(4);
    assert!(!d.studio.ghost.active());
    d.key(Key::Space, CTRL);
    d.idle(4);
    assert!(!d.studio.ghost.active());
    assert!(d.studio.last_status.contains("Settings"));
    // The choice is stored with the other studio preferences.
    let saved = serde_json::to_string(&d.studio.producer.studio_prefs()).unwrap();
    assert!(saved.contains("\"autocomplete\":[false,false,false,false]"));
}

#[test]
fn duplicated_clips_only_suggest_their_own_track() {
    let mut d = Desk::new();
    let i = 0;
    let last = d.studio.project.tracks[i].clips.len() - 1;
    d.studio.select(i, Some(last));
    d.studio.dock = Dock::Editor;
    d.idle(1);
    d.studio.duplicate();
    assert!(d.settle());
    let idea = d.studio.ghost.idea().unwrap();
    assert!(!idea.clips.is_empty() && idea.clips.iter().all(|(t, _)| *t == i));
    assert!(idea.cues.is_empty());
}

#[test]
fn asking_past_the_end_writes_a_section_for_every_track() {
    let mut d = Desk::new();
    d.studio.dock = Dock::Mixer;
    d.studio.beat = d.studio.project.beats();
    let before = d.studio.project.clone();
    d.key(Key::Space, CTRL);
    assert!(d.settle());
    d.key(Key::Tab, Modifiers::NONE);
    let after = &d.studio.project;
    let grown = before
        .tracks
        .iter()
        .zip(&after.tracks)
        .filter(|(a, b)| b.clips.len() > a.clips.len())
        .count();
    assert!(grown >= 4, "{grown}");
    assert_eq!(after.cues.len(), before.cues.len() + 1);
    assert!(d.studio.history.can_undo());
}

#[test]
fn an_answer_for_an_older_edit_is_dropped() {
    let mut d = Desk::chords();
    d.studio.ghost.roll(4., Some(49), false);
    d.idle(2);
    d.studio.ghost.trigger = None;
    d.studio.project.tracks[0].clips[0].notes.pop();
    let before = d.studio.project.clone();
    std::thread::sleep(Duration::from_millis(60));
    d.idle(3);
    d.key(Key::Tab, Modifiers::NONE);
    assert_eq!(d.studio.project, before);
}

#[test]
fn a_requested_section_past_the_end_is_scrolled_into_view() {
    let mut d = Desk::new();
    d.studio.dock = Dock::Mixer;
    d.studio.zoom = 4.;
    d.idle(2);
    let song = d.studio.project.beats();
    d.studio.beat = song;
    let ctx = d.ctx.clone();
    d.studio.suggest_now(&ctx);
    assert!(d.settle());
    let end = d.studio.ghost.end();
    assert!(end > song);
    d.idle(2);
    let (left, scale, width) = d.studio.arrangement_scale(1480.);
    assert!(left + end * scale <= width + 1.);
    let from = d.studio.lane.offset;
    assert!((from..from + 1480. - left).contains(&(song * scale)));
    d.key(Key::Escape, Modifiers::NONE);
    assert_eq!(d.studio.ghost.end(), 0.);
}

#[test]
fn preview_renders_the_tab_edit_and_escape_returns_to_the_playhead() {
    let mut d = Desk::chords();
    d.studio.project.repeat = true;
    d.studio.project.loop_start = 0.;
    d.studio.project.loop_end = 4.;
    d.key(Key::Space, CTRL);
    assert!(d.settle());
    let before = d.studio.project.clone();
    let idea = d.studio.ghost.idea().unwrap();
    let (song, start, end) = listen::mix(&before, idea).unwrap();
    assert!(!song.repeat && start == 7. && end > 8.);
    let mut renderer = audio::Renderer::new(&song, 48000, false);
    renderer.seek(8.);
    assert!((0..4096).any(|_| renderer.next().unwrap()[0].abs() > 0.001));
    assert_eq!(d.studio.project, before);
    d.studio.playing = true;
    d.studio.beat = start;
    d.studio.ghost.listen_origin = Some(3.);
    d.key(Key::Escape, Modifiers::NONE);
    assert!(!d.studio.playing);
    assert_eq!(d.studio.beat, 3.);
    assert_eq!(d.studio.project, before);
    d.studio.suggest_now(&d.ctx);
    assert!(d.settle());
    d.key(Key::Tab, Modifiers::NONE);
    assert_eq!(d.studio.project.tracks, song.tracks);
    assert!(d.studio.project.repeat);
}

#[test]
fn click_in_compact_lyric_preview_keeps_caret_and_accepts_all_lines() {
    let mut d = Desk::lyrics(vec2(800., 620.), 244.);
    let next = ["Beneath the sky", "The morning light", "One last goodbye"];
    d.propose("waved goodbye", &next);
    let press = |d: &mut Desk, pos: Pos2| {
        d.tick(vec![Event::PointerMoved(pos)], Modifiers::NONE);
        for pressed in [true, false] {
            d.tick(
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
                Modifiers::NONE,
            );
        }
    };
    let card = d.studio.ghost.lyric_card.get().unwrap();
    press(&mut d, card.center());
    let pill = d.studio.ghost.pill.unwrap();
    d.studio.ghost.listen_origin = Some(2.);
    d.studio.playing = true;
    press(&mut d, pill.left_center() + vec2(17., 0.));
    assert!(!d.studio.playing && d.studio.beat == 2.);
    assert_eq!(d.studio.project.cues.len(), 3);
    press(&mut d, pill.left_center() + vec2(53., 0.));
    for line in next {
        assert!(
            d.studio.project.cues.iter().any(|c| c.text == line),
            "{line}"
        );
    }
}
