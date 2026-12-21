//! Drive the scheduler and keys without a window or worker timing.
use super::*;
use eframe::App;

struct Desk {
    ctx: Context,
    studio: Studio,
    frame: eframe::Frame,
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
        };
        d.idle(3);
        d
    }
    fn tick(&mut self, events: Vec<Event>, modifiers: Modifiers) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1500., 900.))),
            modifiers,
            events,
            ..Default::default()
        };
        let (studio, frame) = (&mut self.studio, &mut self.frame);
        let _ = self.ctx.run(raw, |ctx| studio.update(ctx, frame));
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
fn alternatives_cycle_and_tab_takes_the_one_shown() {
    let mut d = Desk::chords();
    d.key(Key::Space, CTRL);
    assert!(d.settle());
    let first = d.studio.ghost.idea().unwrap().clone();
    d.key(Key::ArrowDown, Modifiers::ALT);
    let second = d.studio.ghost.idea().unwrap().clone();
    assert_ne!(first, second);
    d.key(Key::ArrowUp, Modifiers::ALT);
    assert_eq!(d.studio.ghost.idea(), Some(&first));
    d.key(Key::ArrowDown, Modifiers::ALT);
    d.key(Key::Tab, Modifiers::NONE);
    let notes = &d.studio.selected().unwrap().notes;
    assert_eq!(notes[6..], second.notes.unwrap().notes[..]);
    assert_eq!(d.last(), 28.);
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
fn a_context_switch_or_escape_clears_the_preview() {
    for step in 0..4 {
        let mut d = Desk::chords();
        d.key(Key::Space, CTRL);
        assert!(d.settle());
        let before = d.studio.project.clone();
        match step {
            0 => d.studio.dock = Dock::Mixer,
            1 => d.studio.select(0, None),
            2 => d.key(Key::Escape, Modifiers::NONE),
            _ => d.studio.workspace_action(Action::New),
        }
        d.idle(3);
        assert!(!d.studio.ghost.active(), "step {step}");
        if step < 3 {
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
    assert!(d.studio.status.contains("Settings"));
    // The choice is stored with the other studio preferences.
    let saved = serde_json::to_string(&prefs).unwrap();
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
