//! Everything Vibe can do, by name. For people who would rather type than look for a button.
use super::settings::Page;
use super::shortcuts::Command;
use super::*;
use crate::producer::places::CONTROLS;

#[derive(Default)]
pub(super) struct Palette {
    pub(super) open: bool,
    query: String,
    at: usize,
}

#[derive(Clone)]
enum Go {
    Run(Command),
    Browser,
    Open(Page),
    Thread(usize, u64),
    Project(usize),
    Around,
    Tour(usize),
    Point(usize),
}
struct Entry {
    name: String,
    /// Shown on the right: a shortcut, or where the entry lives.
    note: String,
    /// Other words people may look for.
    also: &'static str,
    go: Go,
}

impl Entry {
    fn rank(&self, query: &str) -> Option<usize> {
        rank(&self.name, &[self.also, &self.note], query)
    }
}

/// How well a name answers a search. Every word has to appear. Lower is better.
pub(super) fn rank(name: &str, others: &[&str], query: &str) -> Option<usize> {
    let name = name.to_lowercase();
    let mut worst = 0;
    for word in query.split_whitespace() {
        let score = if name.starts_with(word) {
            0
        } else if name.split([' ', '·', '&']).any(|w| w.starts_with(word)) {
            1
        } else if name.contains(word) {
            2
        } else if others.iter().any(|o| o.to_lowercase().contains(word)) {
            3
        } else {
            return None;
        };
        worst = worst.max(score);
    }
    Some(worst)
}

impl Studio {
    fn palette_entries(&mut self) -> Vec<Entry> {
        let mut all: Vec<Entry> = Command::all()
            .filter(|c| !matches!(c, Command::Palette | Command::AltRedo))
            .map(|c| Entry {
                name: c.name().into(),
                note: self.key_hint(c),
                also: c.words(),
                go: Go::Run(c),
            })
            .collect();
        all.push(Entry {
            name: "Browse sounds and files".into(),
            note: String::new(),
            also: "samples loops presets browser library",
            go: Go::Browser,
        });
        for page in Page::all() {
            all.push(Entry {
                name: format!("Settings · {}", page.title()),
                note: String::new(),
                also: "preferences options account model login",
                go: Go::Open(page),
            });
        }
        all.push(Entry {
            name: "Show me around Vibe".into(),
            note: "Tour".into(),
            also: "help tutorial learn start guide",
            go: Go::Around,
        });
        for (i, t) in self.saved_tours().iter().enumerate() {
            all.push(Entry {
                name: t.name.clone(),
                note: "Tour".into(),
                also: "saved lesson",
                go: Go::Tour(i),
            });
        }
        for i in 0..self.project_count() {
            let (project, owner, _) = self.project_at(i);
            if i != self.project_index() {
                all.push(Entry {
                    name: project.name.clone(),
                    note: "Project".into(),
                    also: "switch tab song",
                    go: Go::Project(i),
                });
            }
            for t in owner.all().filter(|t| !t.archived()) {
                all.push(Entry {
                    name: t.caption().lines().next().unwrap_or_default().into(),
                    note: format!("Thread · {}", project.name),
                    also: "chat conversation",
                    go: Go::Thread(i, t.id()),
                });
            }
        }
        for (i, c) in CONTROLS.iter().enumerate() {
            all.push(Entry {
                name: c.name.clone(),
                note: format!("Show · {}", c.place.title()),
                also: c.place.words(),
                go: Go::Point(i),
            });
        }
        all
    }
    /// What fits, best first. Doing something comes before being shown where it
    /// is, and controls wait for a word to look for.
    fn palette_found(&mut self, query: &str) -> Vec<Entry> {
        let mut found: Vec<_> = self
            .palette_entries()
            .into_iter()
            .map(|e| (matches!(e.go, Go::Point(_)), e))
            .filter(|(point, _)| !point || !query.is_empty())
            .filter_map(|(point, e)| Some(((point, e.rank(query)?), e)))
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, e)| e).collect()
    }
    fn go(&mut self, ctx: &Context, go: Go) {
        match go {
            Go::Run(command) => self.run_command(ctx, command),
            Go::Browser => self.library.open = true,
            Go::Open(page) => {
                self.settings_open = true;
                self.book.page = page;
            }
            Go::Thread(i, id) => self.queue(Action::Thread(i, id)),
            Go::Project(i) => self.queue(Action::SwitchProject(i)),
            Go::Around => self.look_around(ctx),
            Go::Tour(i) => {
                if let Some(tour) = self.saved_tours().get(i).cloned() {
                    self.run_tour(ctx, &tour);
                }
            }
            Go::Point(i) => self.point_at(ctx, &CONTROLS[i]),
        }
    }
    pub(super) fn palette_window(&mut self, ctx: &Context) {
        if !self.palette.open {
            return;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if key(Key::Escape) {
            self.palette = Palette::default();
            return;
        }
        let (up, down, enter) = (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter));
        let query = self.palette.query.trim().to_lowercase();
        let found = self.palette_found(&query);
        let last = found.len().saturating_sub(1);
        let mut at = self.palette.at.min(last);
        if up {
            at = at.saturating_sub(1);
        }
        if down {
            at = (at + 1).min(last);
        }
        let mut chosen = enter.then(|| found.get(at).map(|e| e.go.clone())).flatten();
        let mut open = true;
        let height = (ctx.screen_rect().height() - 200.).clamp(150., 380.);
        let mut typed = false;
        studio_window(ctx, "Find any action", &mut open, 480., |ui| {
            ui.spacing_mut().item_spacing.y = 6.;
            let field = ui.add(input_box(
                TextEdit::singleline(&mut self.palette.query)
                    .desired_width(f32::INFINITY)
                    .char_limit(120)
                    .hint_text(RichText::new("What do you want to do?").color(DIM)),
                true,
            ));
            field.request_focus();
            typed = field.changed();
            ui.spacing_mut().item_spacing.y = 1.;
            ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if found.is_empty() {
                        ui.add_space(6.);
                        label(
                            ui,
                            "Nothing by that name. Ask Cue instead: describe what you want.",
                        );
                    }
                    for (i, e) in found.iter().enumerate() {
                        let size = vec2(ui.available_width() - 8., 30.);
                        let (r, hit) = ui.allocate_exact_size(size, Sense::click());
                        if i == at && (up || down) {
                            hit.scroll_to_me(None);
                        }
                        if ui.is_rect_visible(r) {
                            let p = ui.painter();
                            let face = quiet_face(p, r, &hit, i == at);
                            let note =
                                p.layout_no_wrap(e.note.clone(), FontId::proportional(12.), DIM);
                            let right = face.right() - 10.;
                            let room = note.mesh_bounds.width().clamp(0., 180.);
                            let from = pos2(right - room, face.center().y);
                            super::thread_browser::clipped(
                                p,
                                from,
                                room + 2.,
                                &e.note,
                                FontId::proportional(12.),
                                DIM,
                            );
                            let left = face.left_center() + vec2(10., 0.);
                            super::thread_browser::clipped(
                                p,
                                left,
                                from.x - left.x - 12.,
                                &e.name,
                                FontId::proportional(14.),
                                FG,
                            );
                        }
                        hit.widget_info(|| {
                            WidgetInfo::selected(
                                WidgetType::SelectableLabel,
                                true,
                                i == at,
                                &e.name,
                            )
                        });
                        if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            chosen = Some(e.go.clone());
                        }
                    }
                });
        });
        self.palette.at = if typed { 0 } else { at };
        if chosen.is_some() || !open {
            self.palette = Palette::default();
        }
        if let Some(go) = chosen {
            self.go(ctx, go);
        }
    }
}

#[test]
fn the_palette_finds_actions_by_everyday_words() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let top =
        |s: &mut Studio, query: &str| s.palette_found(query).into_iter().next().map(|e| e.name);
    assert_eq!(top(&mut s, "mixer").as_deref(), Some("Show mixer"));
    assert_eq!(top(&mut s, "volume").as_deref(), Some("Show mixer"));
    assert_eq!(top(&mut s, "render").as_deref(), Some("Export audio"));
    assert_eq!(
        top(&mut s, "sett prov").as_deref(),
        Some("Settings · Providers")
    );
    for query in ["cue", "producer"] {
        assert!(s.palette_found(query).iter().any(|e| e.name == "Focus Cue"));
    }
    assert_eq!(top(&mut s, "qqqq"), None);
    // Typing and pressing Enter does it, then the window goes away.
    s.palette.open = true;
    let mut frame = eframe::Frame::_new_kittest();
    let press = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    use eframe::App;
    for events in [
        vec![],
        vec![],
        vec![Event::Text("automation".into())],
        vec![],
        vec![press(Key::Enter)],
    ] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| s.update(ctx, &mut frame));
    }
    assert!(!s.palette.open && s.dock == Dock::Automation);
}
