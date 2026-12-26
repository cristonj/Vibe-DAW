//! Every page of Settings, drawn and used the way a musician would.
use super::*;
use crate::panel::Standing;
use crate::providers::Provider;
use eframe::App;

struct Desk {
    ctx: Context,
    s: Studio,
    size: Vec2,
}
impl Desk {
    fn new(size: Vec2) -> Self {
        let ctx = Context::default();
        let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        s.settings_open = true;
        s.updates.example();
        s.producer.example_accounts();
        s.book.example();
        Self { ctx, s, size }
    }
    fn tick(&mut self, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        self.ctx.run(input, |ctx| self.s.update(ctx, &mut frame))
    }
    fn open(&mut self, page: Page) -> FullOutput {
        self.s.book.page = page;
        for _ in 0..3 {
            self.tick(vec![]);
        }
        self.tick(vec![])
    }
    fn click(&mut self, name: &str) -> FullOutput {
        let out = self.tick(vec![]);
        let at = find(&out, name).unwrap_or_else(|| panic!("No {name:?} to click"));
        self.press(at)
    }
    fn press(&mut self, at: Rect) -> FullOutput {
        for pressed in [true, false] {
            self.tick(vec![
                Event::PointerMoved(at.center()),
                Event::PointerButton {
                    pos: at.center(),
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.tick(vec![]);
        self.tick(vec![])
    }
}
fn texts(out: &FullOutput) -> Vec<(String, Rect, Rect)> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if !t.galley.text().trim().is_empty() => Some((
                t.galley.text().to_owned(),
                t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                s.clip_rect,
            )),
            _ => None,
        })
        .filter(|(_, r, clip)| clip.contains(r.center()))
        .collect()
}
fn find(out: &FullOutput, name: &str) -> Option<Rect> {
    texts(out)
        .into_iter()
        .rev()
        .find(|(t, ..)| t == name)
        .map(|(_, r, _)| r)
}

#[test]
fn every_page_fits_small_and_large_windows_without_overlaps() {
    for size in [vec2(720., 480.), vec2(1000., 680.), vec2(1600., 1000.)] {
        let mut d = Desk::new(size);
        for page in Page::LIST.iter().flat_map(|(_, pages)| *pages) {
            let out = d.open(*page);
            let close = d.ctx.screen_rect();
            // Only what belongs to the window: it is drawn last, after its title.
            let all = texts(&out);
            let start = all.iter().position(|t| t.0 == "Settings").unwrap();
            let own = &all[start..];
            for (i, (text, r, clip)) in own.iter().enumerate() {
                assert!(
                    r.left() >= clip.left() - 1. && r.right() <= clip.right() + 1.,
                    "{page:?} at {size:?} cuts off {text:?}"
                );
                assert!(close.x_range().contains(r.left()) && r.right() <= close.right());
                for (other, o, _) in &own[i + 1..] {
                    let both = r.intersect(*o);
                    assert!(
                        !(both.width() > 1. && both.height() > 1.),
                        "{page:?} at {size:?}: {text:?} covers {other:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn page_buttons_stay_under_the_pointer_and_keys_line_up() {
    let mut d = Desk::new(vec2(1152., 720.));
    let mut spots = vec![];
    for page in Page::all() {
        let out = d.open(page);
        let of = |name: &str| texts(&out).into_iter().find(|t| t.0 == name).unwrap().1.min;
        spots.push([of("Settings"), of("Audio & MIDI"), of("Updates & about")]);
    }
    assert!(spots.iter().all(|s| *s == spots[0]), "{spots:?}");
    let out = d.open(Page::Shortcuts);
    let right = |name: &str| find(&out, name).unwrap().right();
    assert!((right("Space") - right("PageDown")).abs() < 1.);
    assert!(find(&out, "Playback and recording").is_some());
}

#[test]
fn providers_show_plans_and_change_from_their_own_cards() {
    let mut d = Desk::new(vec2(1100., 1100.));
    let out = d.open(Page::Providers);
    for text in [
        "OpenAI · Codex",
        "Google · Antigravity",
        "Anthropic · Claude Code",
        "Update to 0.181.0",
        "Check for update",
        "Up to date",
        "42% used",
        "93% used",
    ] {
        assert!(find(&out, text).is_some(), "Missing {text}");
    }
    assert!(
        texts(&out).iter().all(|t| !t.0.contains("T3")),
        "Vibe updates every client itself"
    );
    // Every account works at the same time. None of them is "the" provider.
    assert!(find(&out, "In use").is_none() && find(&out, "Use").is_none());
    for p in Provider::ALL {
        assert_eq!(d.s.producer.account(p).standing, Standing::Connected);
    }
    // Signing out everywhere asks first.
    d.click("Sign out…");
    let out = d.tick(vec![]);
    assert!(find(&out, "Sign out everywhere").is_some());
    d.click("Cancel");
    d.s.producer.leave(Provider::Google);
    assert_eq!(
        d.s.producer.account(Provider::Google).standing,
        Standing::Disconnected
    );
    let out = d.tick(vec![]);
    assert!(find(&out, "Turned off in Vibe").is_some());
}

#[test]
fn usage_adds_up_and_filters_by_time() {
    let mut d = Desk::new(vec2(1100., 900.));
    let tokens = |d: &mut Desk| {
        let out = d.tick(vec![]);
        let all = texts(&out);
        let at = all.iter().position(|t| t.0 == "Tokens").unwrap();
        all[at - 1].0.clone()
    };
    d.open(Page::Usage);
    let month = tokens(&mut d);
    // The choice above the totals, not the tile of the same name below them.
    let span = |d: &mut Desk, name: &str| {
        let out = d.tick(vec![]);
        let at = texts(&out).into_iter().find(|t| t.0 == name).unwrap().1;
        d.press(at);
    };
    span(&mut d, "7 days");
    let week = tokens(&mut d);
    assert!(month != week, "{month} and {week}");
    span(&mut d, "All time");
    assert_eq!(tokens(&mut d), month);
    assert!(find(&d.tick(vec![]), "Everything on your ChatGPT account").is_some());
}

#[test]
fn choices_reach_the_studio_and_survive_a_restart() {
    let mut d = Desk::new(vec2(1100., 900.));
    d.open(Page::General);
    d.click("Left");
    assert!(d.s.producer_left);
    d.click("Minutes");
    assert!(d.s.count_time);
    d.open(Page::Sound);
    d.click("System default · Headphones");
    d.click("Studio interface");
    assert_eq!(
        d.s.producer.devices().output.as_deref(),
        Some("Studio interface")
    );
    d.s.producer.set_wishes("Keep replies short.".into());
    let note = crate::producer::memory::Note::song("Dry drums", "No room on the kit");
    d.s.producer.notes().push(note);
    d.open(Page::Producer);
    d.click("Forget");
    assert!(d.s.producer.notes().is_empty());
    d.open(Page::About);
    d.click("Restore defaults");
    assert!(d.s.count_time, "it asks first");
    d.click("Reset");
    assert!(!d.s.producer_left && !d.s.count_time);
    assert!(d.s.producer.devices().output.is_none());
    assert_eq!(d.s.producer.wishes(), "Keep replies short.");
}
