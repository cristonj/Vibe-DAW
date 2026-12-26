//! Everything about Vibe itself: how the studio looks and behaves, sound and
//! instruments, Producer and its providers, and what is kept on this computer.
use super::*;
use crate::panel::StudioPrefs;
use std::time::Instant;

mod files;
mod providers;
mod sound;
mod usage;

/// The pages, in the order of the list on the left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Page {
    #[default]
    General,
    Sound,
    Editing,
    Shortcuts,
    Producer,
    Providers,
    Usage,
    Files,
    About,
}
impl Page {
    /// Pages under the part of Vibe they belong to.
    const LIST: [(&'static str, &'static [Self]); 3] = [
        (
            "Studio",
            &[Self::General, Self::Sound, Self::Editing, Self::Shortcuts],
        ),
        ("Cue", &[Self::Producer, Self::Providers, Self::Usage]),
        ("Vibe", &[Self::Files, Self::About]),
    ];
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Sound => "Audio & MIDI",
            Self::Editing => "Editing",
            Self::Shortcuts => "Shortcuts",
            Self::Producer => "Behavior",
            Self::Providers => "Providers",
            Self::Usage => "Usage",
            Self::Files => "Files & sharing",
            Self::About => "Updates & about",
        }
    }
    pub(super) fn all() -> impl Iterator<Item = Self> {
        Self::LIST.iter().flat_map(|(_, pages)| *pages).copied()
    }
    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::LIST
            .iter()
            .flat_map(|(_, pages)| *pages)
            .copied()
            .find(|p| format!("{p:?}").eq_ignore_ascii_case(name))
    }
    fn paint_icon(self, p: &Painter, at: Pos2, ink: Color32) {
        let drawn = match self {
            Self::General => Icon::Settings,
            Self::Sound => Icon::Instrument(Sound::Audio),
            Self::Editing => Icon::Pen,
            Self::Shortcuts => return keyboard(p, at, ink),
            Self::Producer => Icon::Producer,
            Self::Providers => Icon::Brain,
            Self::Usage => return bars(p, at, ink),
            Self::Files => Icon::Folder,
            Self::About => Icon::Update,
        };
        icon(p, at, drawn, ink);
    }
}

/// A computer keyboard, drawn like the other icons.
fn keyboard(p: &Painter, at: Pos2, ink: Color32) {
    let body = Rect::from_center_size(at, vec2(16., 11.));
    p.rect_stroke(body, 2.5, Stroke::new(1.6_f32, ink), StrokeKind::Inside);
    for (y, keys) in [(-2., [-4.5, -1.5, 1.5, 4.5].as_slice()), (2., &[-4.5, 4.5])] {
        for x in keys {
            p.circle_filled(at + vec2(*x, y), 0.9, ink);
        }
    }
    let space = [at + vec2(-2., 2.), at + vec2(2., 2.)];
    p.line_segment(space, Stroke::new(1.6_f32, ink));
}
/// A bar chart.
fn bars(p: &Painter, at: Pos2, ink: Color32) {
    for (x, tall) in [(-5., 6.), (0., 12.), (5., 9.)] {
        let foot = at + vec2(x, 6.);
        let bar = Rect::from_min_max(foot - vec2(1.25, tall), foot + vec2(1.25, 0.));
        p.rect_filled(bar, 1., ink);
    }
}

/// What the Settings window remembers while Vibe runs.
#[derive(Default)]
pub(crate) struct Book {
    pub page: Page,
    providers: providers::Asked,
    usage: usage::Counted,
    sound: sound::Found,
    files: files::Sizes,
}

impl Book {
    /// Sample numbers for documentation captures.
    pub(super) fn example(&mut self) {
        self.providers.example();
    }
}

/// The heading of a group of rows.
pub(super) fn group(ui: &mut Ui, name: &str) {
    if ui.cursor().top() > ui.max_rect().top() + 1. {
        ui.add_space(12.);
    }
    ui.label(title(name, 15.));
    ui.add_space(2.);
}
/// One setting: its name with an optional note on the left, its controls on the right.
pub(super) fn row(ui: &mut Ui, name: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    let full = ui.available_width();
    let split = (full * 0.56).round();
    let p = ui.painter().clone();
    let head = p.layout(name.into(), FontId::proportional(13.5), FG, split);
    let body =
        (!note.is_empty()).then(|| p.layout(note.into(), FontId::proportional(12.), DIM, split));
    let text = head.size().y + body.as_ref().map_or(0., |g| g.size().y + 1.);
    let (rect, whole) = ui.allocate_exact_size(vec2(full, (text + 16.).max(38.)), Sense::hover());
    let whole = whole.grouped(name);
    if !note.is_empty() {
        ui.ctx()
            .accesskit_node_builder(whole.id, |node| node.set_description(note));
    }
    let mut at = pos2(rect.left(), rect.center().y - text / 2.);
    let next = at.y + head.size().y + 1.;
    p.galley(at, head, FG);
    if let Some(body) = body {
        at.y = next;
        p.galley(at, body, DIM);
    }
    line(
        &p,
        rect.left_bottom(),
        rect.right_bottom(),
        Color32::from_white_alpha(16),
    );
    let side = rect.with_min_x(rect.left() + split + 10.);
    let mut side = ui.new_child(
        UiBuilder::new()
            .id_salt(name)
            .max_rect(side)
            .layout(Layout::right_to_left(Align::Center)),
    );
    side.spacing_mut().item_spacing.x = 6.;
    control(&mut side);
}
/// A row that is on or off.
pub(super) fn flag(ui: &mut Ui, name: &str, note: &str, on: &mut bool) -> bool {
    let mut changed = false;
    row(ui, name, note, |ui| {
        let hit = ui.add(switch(on, "", ACCENT));
        let on = *on;
        hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, name));
        changed = hit.changed();
    });
    changed
}
/// A few choices side by side, for a row that lays out from the right.
fn choices<T: Copy>(ui: &mut Ui, all: &[(T, &str)], on: impl Fn(T) -> bool) -> Option<T> {
    let mut picked = None;
    for &(value, name) in all.iter().rev() {
        if ui.add(InkButton::selectable(on(value), name)).clicked() {
            picked = Some(value);
        }
    }
    picked
}

fn zoom_slider(ui: &mut Ui, zoom: &mut f32) {
    let (r, hit) = ui.allocate_exact_size(vec2(106., 23.), Sense::click_and_drag());
    let lane = r.shrink2(vec2(7., 0.));
    let mut percent = *zoom * 100.;
    value_menu(&hit, &mut percent, ZOOM_MIN * 100.0..=ZOOM_MAX * 100., 100.);
    let span = (ZOOM_MAX / ZOOM_MIN).ln();
    let z = (percent / (100. * ZOOM_MIN)).ln() / span;
    let next = travel(
        &hit,
        z,
        lane.left(),
        lane.width(),
        false,
        -ZOOM_MIN.ln() / span,
    );
    *zoom = (ZOOM_MIN * (next * span).exp()).clamp(ZOOM_MIN, ZOOM_MAX);
    slider_thumb(
        ui.painter(),
        lane,
        next,
        ACCENT,
        hit.hovered() || hit.dragged(),
        false,
    );
    hit.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Zoom · Shift for fine control");
}

pub(super) const GUIDE: &str = "https://github.com/cristonj/Vibe-DAW/blob/main/docs/guide.md";

impl Studio {
    pub(super) fn restore_defaults(&mut self, ctx: &Context) {
        // Favorites are the musician's own, not a setting to put back.
        let volumes = self.producer.studio_prefs().volumes;
        self.producer.set_studio_prefs(StudioPrefs {
            volumes,
            toured: true,
            ..Default::default()
        });
        self.producer.set_devices(Default::default());
        self.apply_devices();
        self.apply_prefs();
        self.reset_layout(ctx);
    }
    fn reset_layout(&mut self, ctx: &Context) {
        self.panes = Default::default();
        self.show_producer = true;
        ctx.data_mut(|data| {
            use containers::panel::PanelState;
            data.remove::<PanelState>(Id::new("producer"));
            data.remove::<PanelState>(Id::new(("dock", self.workspace.id, false)));
        });
        ctx.request_repaint();
    }

    /// Load saved defaults into the live studio.
    pub(super) fn apply_prefs(&mut self) {
        let p = self.producer.studio_prefs();
        self.snap = p.snap;
        self.zoom = p.zoom;
        self.velocity = p.velocity;
        self.length = p.length;
        self.in_key = p.in_key;
        self.right_erases = p.right_erases;
        self.show_producer = p.show_producer;
        self.producer_left = p.producer_left;
        self.count_time = p.count_time;
        self.panes.tracks_hidden = p.tracks_hidden;
        self.panes.collapsed = p.editor_collapsed;
        self.follow = p.follow;
        self.follow_mode = p.follow_mode;
        self.library.level = p.preview;
        self.metronome = p.metronome;
    }

    /// Persist whatever the musician changed anywhere in the studio. Writes only on change.
    pub(super) fn store_prefs(&mut self) {
        if self.capture.is_some() {
            return;
        }
        let old = self.producer.studio_prefs();
        let next = StudioPrefs {
            snap: self.snap,
            zoom: self.zoom,
            velocity: self.velocity,
            length: self.length,
            in_key: self.in_key,
            right_erases: self.right_erases,
            show_producer: self.show_producer,
            producer_left: self.producer_left,
            count_time: self.count_time,
            tracks_hidden: self.panes.tracks_hidden,
            editor_collapsed: self.panes.collapsed,
            follow: self.follow,
            follow_mode: self.follow_mode,
            preview: self.library.level,
            metronome: self.metronome,
            ..old
        }
        .sanitized();
        self.producer.set_studio_prefs(next);
    }

    pub(super) fn settings_window(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.producer.providers_wanted) {
            self.settings_open = true;
            self.book.page = Page::Providers;
        }
        if !self.settings_open || self.pending.is_some() || self.error.is_some() {
            return;
        }
        let mut open = true;
        let room = ctx.screen_rect().size();
        let width = (room.x - 90.).clamp(560., 800.);
        let height = (room.y - 170.).clamp(160., 760.);
        studio_window(ctx, "Settings", &mut open, width, |ui| {
            ui.spacing_mut().item_spacing = vec2(10., 6.);
            ui.spacing_mut().scroll = style::ScrollStyle {
                bar_width: 6.,
                bar_inner_margin: 8.,
                bar_outer_margin: 2.,
                ..style::ScrollStyle::solid()
            };
            ui.horizontal_top(|ui| {
                let nav = ui.allocate_ui_with_layout(
                    vec2(158., height),
                    Layout::top_down(Align::Min),
                    |ui| self.settings_pages(ui),
                );
                let x = nav.response.rect.left() + 168.;
                let top = nav.response.rect.top();
                ui.painter().vline(
                    x,
                    top..=top + height,
                    Stroke::new(1_f32, Color32::from_white_alpha(24)),
                );
                ui.add_space(12.);
                ui.vertical(|ui| {
                    ScrollArea::vertical()
                        .id_salt(("settings", self.book.page as usize))
                        .auto_shrink([false, false])
                        .min_scrolled_height(height)
                        .max_height(height)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width() - 6.);
                            match self.book.page {
                                Page::General => self.general_page(ui),
                                Page::Sound => self.sound_page(ui),
                                Page::Editing => self.editing_page(ui),
                                Page::Shortcuts => self.edit_keys(ui),
                                Page::Producer => self.producer_page(ui),
                                Page::Providers => self.providers_page(ui),
                                Page::Usage => self.usage_page(ui),
                                Page::Files => self.files_page(ui),
                                Page::About => self.about_page(ui),
                            }
                        });
                });
            });
        });
        self.confirm_reset(ctx);
        if !open {
            self.settings_open = false;
        }
        if !self.settings_open {
            self.keys.recording = None;
        }
    }
    fn settings_pages(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.;
        for (i, (part, pages)) in Page::LIST.into_iter().enumerate() {
            if i > 0 {
                ui.add_space(9.);
            }
            label(ui, part);
            for &page in pages {
                let hit = page_key(ui, page, self.book.page == page);
                if hit.clicked() {
                    self.book.page = page;
                    self.keys.recording = None;
                    self.keys.error.clear();
                }
            }
        }
    }

    fn general_page(&mut self, ui: &mut Ui) {
        group(ui, "Workspace");
        let mut tracks = !self.panes.tracks_hidden;
        let mut editor = !self.panes.collapsed;
        flag(ui, "Track headers", "", &mut tracks);
        flag(ui, "Editor", "", &mut editor);
        flag(ui, "Cue", "", &mut self.show_producer);
        flag(
            ui,
            "Follow playhead",
            "Scroll timelines automatically while the song plays.",
            &mut self.follow,
        );
        row(ui, "Follow style", "Right-click Follow to switch.", |ui| {
            use crate::editor::FollowMode;
            let modes = [(FollowMode::Center, "Center"), (FollowMode::Page, "Page")];
            if let Some(mode) = choices(ui, &modes, |m| m == self.follow_mode) {
                self.follow_mode = mode;
            }
        });
        self.panes.tracks_hidden = !tracks;
        self.panes.collapsed = !editor;
        row(ui, "Cue side", "", |ui| {
            let sides = [(true, "Left"), (false, "Right")];
            if let Some(left) = choices(ui, &sides, |s| s == self.producer_left) {
                self.producer_left = left;
            }
        });
        row(
            ui,
            "Position display",
            "Click the position to switch any time.",
            |ui| {
                let kinds = [(false, "Bars and beats"), (true, "Minutes")];
                if let Some(time) = choices(ui, &kinds, |t| t == self.count_time) {
                    self.count_time = time;
                }
            },
        );
        row(ui, "Timeline zoom", "", |ui| {
            let off = (self.zoom - 1.).abs() > 1e-3;
            if ui.add_enabled(off, InkButton::new("Reset")).clicked() {
                self.zoom = 1.;
            }
            ui.label(format!("{:.0}%", self.zoom * 100.));
            zoom_slider(ui, &mut self.zoom);
        });
        let mut prefs = self.producer.studio_prefs();
        row(ui, "Interface size", "", |ui| {
            let sizes = [0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2.];
            let names = sizes.map(|s| format!("{:.0}%", s * 100.));
            let all: Vec<_> = sizes.into_iter().zip(names.iter().map(|n| &**n)).collect();
            if let Some(size) = menu(ui, &all, prefs.interface) {
                prefs.interface = size;
            }
        });
        self.producer.set_studio_prefs(prefs);
        row(
            ui,
            "Panels and sizes",
            "Puts every panel back where it started.",
            |ui| {
                if ui.ink_button("Reset layout").clicked() {
                    self.reset_layout(&ui.ctx().clone());
                }
            },
        );
        let mut prefs = self.producer.studio_prefs();
        flag(
            ui,
            "Reduce motion",
            "Panels, highlights and the logo change without moving.",
            &mut prefs.calm,
        );
        group(ui, "Show in new projects");
        for (on, name) in prefs
            .auto_panels
            .iter_mut()
            .zip(["Master effects", "Lyrics", "Find"])
        {
            flag(ui, name, "", on);
        }
        self.producer.set_studio_prefs(prefs);
    }

    fn editing_page(&mut self, ui: &mut Ui) {
        group(ui, "Notes and clips");
        row(ui, "Snap", "", |ui| {
            crate::editor::menu::grid_menu(ui, &mut self.snap, "Grid in the editors", false);
        });
        row(ui, "New note length", "", |ui| {
            let all = [
                (0.25, "1/16"),
                (0.5, "1/8"),
                (1., "1/4"),
                (2., "1/2"),
                (4., "Bar"),
            ];
            if let Some(v) = menu(ui, &all, self.length) {
                self.length = v;
            }
        });
        row(ui, "New note velocity", "", |ui| {
            ui.label(format!("{}", (self.velocity * 127.).round() as u8));
            velocity_slider(ui, &mut self.velocity, ACCENT);
            self.velocity = self.velocity.clamp(0.05, 1.);
        });

        flag(
            ui,
            "Right-click removes a note",
            "Ctrl+right-click opens its menu. Dragging with the right button always erases.",
            &mut self.right_erases,
        );

        group(ui, "Suggestions");
        let mut prefs = self.producer.studio_prefs();
        let mut on = prefs.autocomplete.contains(&true);
        let note = format!(
            "Only for the clip, tracks or line you are changing. {} asks any time.",
            self.key_hint(super::shortcuts::Command::Suggest)
        );
        if flag(ui, "Suggest what comes next as I edit", &note, &mut on) {
            prefs.autocomplete = [on; 4];
        }
        ui.add_enabled_ui(on, |ui| {
            for (on, name) in
                prefs
                    .autocomplete
                    .iter_mut()
                    .zip(["Drums", "Notes", "Lyrics", "Arrangement"])
            {
                flag(ui, name, "", on);
            }
        });
        self.producer.set_studio_prefs(prefs);
    }

    fn producer_page(&mut self, ui: &mut Ui) {
        use crate::panel::WISHES;
        let mut prefs = self.producer.studio_prefs();
        group(ui, "What Cue may do");
        flag(
            ui,
            "Listen to the song",
            "Sends audio of the song to providers that can hear.",
            &mut prefs.producer_listen,
        );
        flag(
            ui,
            "Research and samples from the web",
            "Looks up references and finds free recordings to use.",
            &mut prefs.web_research,
        );
        flag(
            ui,
            "Show things on screen",
            "Opens panels and scrolls when that answers you. Off, it asks each time.",
            &mut prefs.guide,
        );
        flag(
            ui,
            "Expand work logs",
            "Shows each step of a reply as it happens.",
            &mut prefs.expand_work,
        );
        self.producer.set_studio_prefs(prefs);

        group(ui, "How you like to work");
        label(
            ui,
            "Sent with every message: your genre, gear, taste, or how much to explain.",
        );
        let mut wishes = self.producer.wishes().to_owned();
        let p = ui.painter().clone();
        let back = p.add(Shape::Noop);
        let hit = ui.add(
            TextEdit::multiline(&mut wishes)
                .frame(false)
                .margin(Margin::symmetric(10, 8))
                .desired_width(f32::INFINITY)
                .desired_rows(5)
                .char_limit(WISHES)
                .hint_text(
                    RichText::new("I play guitar and write indie folk. Keep replies short.")
                        .color(DIM),
                ),
        );
        field_surface(&p, hit.rect, &hit);
        p.set(back, Shape::rect_filled(hit.rect, 7., field_fill(ui)));
        if hit.changed() {
            self.producer.set_wishes(wishes);
        }

        group(ui, "Your own skills");
        let own = crate::producer::skills::personal();
        let note = if own.is_empty() {
            "Put a folder with a SKILL.md inside to teach Cue something new.".to_owned()
        } else {
            let names: Vec<_> = own.iter().map(|g| g.title).collect();
            format!("{}. New ones appear after a restart.", names.join(", "))
        };
        row(ui, "Skills folder", &note, |ui| {
            if ui.ink_button("Open").clicked() {
                open_settings_item(ui.ctx(), Item::Skills);
            }
        });

        group(ui, "What Cue remembers");
        let notes = self.producer.remembered();
        if notes.is_empty() {
            label(
                ui,
                "Nothing yet. It writes down your taste, this song's plan and what worked.",
            );
        }
        for note in notes {
            let mut name = note.name.replace('-', " ");
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase()
            }
            let words: Vec<_> = note.text.split_whitespace().collect();
            let mut text = words.join(" ");
            if let Some((end, _)) = text.char_indices().nth(140) {
                text.truncate(end);
                text.truncate(text.rfind(' ').unwrap_or(end));
                text.push('…');
            }
            row(ui, &name, &text, |ui| {
                if ui.ink_button("Forget").clicked() {
                    self.producer.forget(&note);
                }
            });
        }
    }

    fn about_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.update_controls(ui) {
            self.restart_to_update(&ctx);
        }
        group(ui, "About");
        row(ui, "Look around", "The tour for new users.", |ui| {
            if ui.ink_button("Start").clicked() {
                self.look_around(&ctx);
            }
        });
        const RELEASES: &str = "https://github.com/cristonj/Vibe-DAW/releases";
        const ISSUES: &str = "https://github.com/cristonj/Vibe-DAW/issues";
        for (name, note, url) in [
            ("Guide", "How to do everything in Vibe.", GUIDE),
            ("What’s new", "Every release and what it changed.", RELEASES),
            (
                "Report a problem",
                "Opens the issue list on GitHub.",
                ISSUES,
            ),
        ] {
            row(ui, name, note, |ui| {
                if ui.ink_button("Open").on_hover_text(url).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab(url));
                }
            });
        }
        row(
            ui,
            "Licenses",
            "Vibe is free and open source. This is what it is built from.",
            |ui| {
                if ui.ink_button("Open").clicked() {
                    open_settings_item(&ctx, Item::Licenses);
                }
            },
        );
        let note = "Keeps your projects, accounts and what you told Cue.";
        row(ui, "All settings", note, |ui| {
            if ui.ink_button("Restore defaults").clicked() {
                self.keys.reset = Some(super::shortcuts::Reset::Everything);
            }
        });
        ui.add_space(8.);
        vst_notice(ui);
    }
}

/// One entry of the list on the left.
fn page_key(ui: &mut Ui, page: Page, on: bool) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(158., 30.), Sense::click());
    let p = ui.painter();
    let face = if on {
        let fill = RAISED.lerp_to_gamma(FG, 0.055);
        raised(p, r, CornerRadius::same(6), fill, false)
    } else {
        quiet_face(p, r, &hit, false)
    };
    let ink = if on || hit.hovered() { FG } else { DIM };
    page.paint_icon(p, face.left_center() + vec2(17., 0.), ink);
    let at = face.left_center() + vec2(35., 0.);
    text(p, at, Align2::LEFT_CENTER, page.title(), 13.5, ink);
    hit.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, page.title()));
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

/// A dropdown of values with names.
fn menu(ui: &mut Ui, all: &[(f32, &str)], now: f32) -> Option<f32> {
    let on = |v: f32| (v - now).abs() < 1e-4;
    let name = all.iter().find(|a| on(a.0)).map_or("Custom", |a| a.1);
    let mut picked = None;
    ui.ink_menu_button(name, |ui| {
        for &(v, name) in all {
            if ui.add(InkButton::selectable(on(v), name)).clicked() {
                picked = Some(v);
                ui.close();
            }
        }
    });
    picked
}
#[cfg(test)]
mod tests;
