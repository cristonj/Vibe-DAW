//! Everything Vibe can do, by name. For people who would rather type than look for a button.
use super::settings::Page;
use super::shortcuts::Command;
use super::*;

#[derive(Default)]
pub(super) struct Palette {
    pub(super) open: bool,
    query: String,
    at: usize,
}

#[derive(Clone)]
enum Go {
    Run(Command),
    Show(Dock),
    Browser,
    Open(Page),
    Thread(usize, u64),
    Project(usize),
}
struct Entry {
    name: String,
    /// Shown on the right: a shortcut, or where the entry lives.
    note: String,
    /// Other words people may look for.
    also: &'static str,
    go: Go,
}

/// How well a name answers a search. Every word has to appear. Lower is better.
fn rank(entry: &Entry, query: &str) -> Option<usize> {
    let name = entry.name.to_lowercase();
    let mut worst = 0;
    for word in query.split_whitespace() {
        let score = if name.starts_with(word) {
            0
        } else if name.split([' ', '·', '&']).any(|w| w.starts_with(word)) {
            1
        } else if name.contains(word) {
            2
        } else if entry.also.contains(word) || entry.note.to_lowercase().contains(word) {
            3
        } else {
            return None;
        };
        worst = worst.max(score);
    }
    Some(worst)
}

impl Studio {
    fn palette_entries(&self) -> Vec<Entry> {
        let mut all: Vec<Entry> = Command::all()
            .filter(|c| !matches!(c, Command::Palette | Command::AltRedo))
            .map(|c| Entry {
                name: c.name().into(),
                note: self.key_hint(c),
                also: c.words(),
                go: Go::Run(c),
            })
            .collect();
        for (name, also, dock) in [
            (
                "Show notes and steps",
                "piano roll editor midi drums",
                Dock::Editor,
            ),
            ("Show mixer", "volume pan levels loudness", Dock::Mixer),
            (
                "Show automation",
                "change over time envelope curve",
                Dock::Automation,
            ),
            (
                "Show lyrics and notes",
                "words text sections cues",
                Dock::Cues,
            ),
            ("Show rack", "instruments steps patterns", Dock::Rack),
        ] {
            all.push(Entry {
                name: name.into(),
                note: String::new(),
                also,
                go: Go::Show(dock),
            });
        }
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
        all
    }
    fn go(&mut self, ctx: &Context, go: Go) {
        match go {
            Go::Run(command) => self.run_command(ctx, command),
            Go::Show(dock) => self.dock = dock,
            Go::Browser => self.library.open = true,
            Go::Open(page) => {
                self.settings_open = true;
                self.book.page = page;
            }
            Go::Thread(i, id) => self.queue(Action::Thread(i, id)),
            Go::Project(i) => self.queue(Action::SwitchProject(i)),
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
        let mut found: Vec<_> = self
            .palette_entries()
            .into_iter()
            .filter_map(|e| Some((rank(&e, &query)?, e)))
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        let last = found.len().saturating_sub(1);
        let mut at = self.palette.at.min(last);
        if up {
            at = at.saturating_sub(1);
        }
        if down {
            at = (at + 1).min(last);
        }
        let mut chosen = enter
            .then(|| found.get(at).map(|(_, e)| e.go.clone()))
            .flatten();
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
                            "Nothing by that name. Ask Producer instead: describe what you want.",
                        );
                    }
                    for (i, (_, e)) in found.iter().enumerate() {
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
    let top = |s: &Studio, query: &str| {
        let mut all: Vec<_> = s
            .palette_entries()
            .into_iter()
            .filter_map(|e| Some((rank(&e, query)?, e)))
            .collect();
        all.sort_by_key(|(rank, _)| *rank);
        all.into_iter().next().map(|(_, e)| e.name)
    };
    assert_eq!(top(&s, "mixer").as_deref(), Some("Show mixer"));
    assert_eq!(top(&s, "volume").as_deref(), Some("Show mixer"));
    assert_eq!(top(&s, "render").as_deref(), Some("Export audio"));
    assert_eq!(
        top(&s, "sett prov").as_deref(),
        Some("Settings · Providers")
    );
    assert_eq!(top(&s, "qqqq"), None);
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
