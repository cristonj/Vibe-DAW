//! One place for workspace layout, editing defaults, sounds, projects and accounts.
//! Studio preferences persist in the producer preference file.
use super::*;
use crate::panel::StudioPrefs;

fn zoom_slider(ui: &mut Ui, zoom: &mut f32) {
    let (r, hit) = ui.allocate_exact_size(vec2(106., 23.), Sense::click_and_drag());
    let lane = r.shrink2(vec2(7., 0.));
    let mut percent = *zoom * 100.;
    value_menu(
        &hit,
        &mut percent,
        ZOOM_MIN * 100.0..=ZOOM_MAX * 100.,
        100.,
        None,
    );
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

const GRIDS: [(f32, &str); 6] = [
    (1., "1 beat"),
    (0.5, "1/8"),
    (0.25, "1/16"),
    (0.125, "1/32"),
    (1. / 3., "1/8 triplet"),
    (1. / 6., "1/16 triplet"),
];

impl Studio {
    fn reset_layout(&mut self, ctx: &Context) {
        self.panes = Default::default();
        self.show_producer = true;
        ctx.data_mut(|data| {
            use containers::panel::PanelState;
            data.remove::<PanelState>(Id::new("producer"));
            for dock in [Dock::Editor, Dock::Mixer, Dock::Automation, Dock::Cues] {
                data.remove::<PanelState>(Id::new(("dock", self.workspace.id, dock, false)));
            }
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
        self.show_producer = p.show_producer;
        self.producer_left = p.producer_left;
        self.panes.tracks_hidden = p.tracks_hidden;
        self.panes.collapsed = p.editor_collapsed;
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
            show_producer: self.show_producer,
            producer_left: self.producer_left,
            tracks_hidden: self.panes.tracks_hidden,
            editor_collapsed: self.panes.collapsed,
            ..old
        }
        .sanitized();
        self.producer.set_studio_prefs(next);
    }

    pub(super) fn settings_window(&mut self, ctx: &Context) {
        if !self.settings_open || self.pending.is_some() || self.error.is_some() {
            return;
        }
        let mut open = true;
        let mut menu = None;
        let mut cloud = false;
        let mut reset_all = false;
        let mut restart = false;
        studio_window(ctx, "Settings", &mut open, 540., |ui| {
            ui.spacing_mut().item_spacing = vec2(10., 8.);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for (i, name) in [
                    "General",
                    "Editing",
                    "Shortcuts",
                    "Producer & accounts",
                    "Updates",
                ]
                .iter()
                .enumerate()
                {
                    if tab(ui, name, self.keys.page == i).clicked() {
                        self.keys.page = i;
                        self.keys.recording = None;
                        self.keys.error.clear();
                    }
                }
            });
            ui.separator();
            let page = self.keys.page;
            ui.spacing_mut().scroll = style::ScrollStyle {
                bar_width: 6.,
                bar_inner_margin: 8.,
                bar_outer_margin: 2.,
                ..style::ScrollStyle::solid()
            };
            let height = (ctx.screen_rect().height() - 165.).clamp(160., 456.);
            ScrollArea::vertical()
                .id_salt(("settings", page))
                .auto_shrink([false, false])
                .max_height(height)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width() - 5.);

                    match page {
                        0 => {
                            // Workspace
                            ui.horizontal(|ui| {
                                ui.label(title("Workspace", 15.));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            InkButton::new(title("Reset layout", 12.5).color(DIM))
                                                .frame_when_inactive(false),
                                        )
                                        .clicked()
                                    {
                                        self.reset_layout(ctx);
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                let mut tracks = !self.panes.tracks_hidden;
                                let mut editor = !self.panes.collapsed;
                                ui.add(switch(&mut tracks, "Track headers", ACCENT));
                                ui.add(switch(&mut editor, "Editor", ACCENT));
                                ui.add(switch(&mut self.show_producer, "Producer", ACCENT));
                                self.panes.tracks_hidden = !tracks;
                                self.panes.collapsed = !editor;
                            });
                            ui.horizontal(|ui| {
                                ui.label("Producer side");
                                if ui
                                    .add(InkButton::selectable(self.producer_left, "Left"))
                                    .clicked()
                                {
                                    self.producer_left = true;
                                }
                                if ui
                                    .add(InkButton::selectable(!self.producer_left, "Right"))
                                    .clicked()
                                {
                                    self.producer_left = false;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Zoom");
                                zoom_slider(ui, &mut self.zoom);
                                ui.label(format!("{:.0}%", self.zoom * 100.));
                                if ui.ink_button("100%").clicked() {
                                    self.zoom = 1.;
                                }
                            });
                            ui.separator();

                            // Sounds
                            ui.label(title("Control sounds", 15.));
                            self.sound_options(ui);
                            ui.separator();

                            let mut prefs = self.producer.studio_prefs();
                            ui.label(title("Projects", 15.));
                            if ui
                                .add(switch(
                                    &mut prefs.reopen_last,
                                    "Reopen last project at launch",
                                    ACCENT,
                                ))
                                .changed()
                            {
                                self.producer.set_studio_prefs(prefs);
                            }
                            ui.horizontal(|ui| {
                                let count = self.projects.recent.paths().len();
                                label(
                                    ui,
                                    &format!(
                                        "{count} recent project{}",
                                        if count == 1 { "" } else { "s" }
                                    ),
                                );
                                if ui
                                    .add_enabled(count > 0, InkButton::new("Clear recents"))
                                    .on_hover_text("Files stay on disk.")
                                    .clicked()
                                {
                                    for p in self.projects.recent.paths().to_vec() {
                                        self.projects.recent.forget(&p);
                                    }
                                }
                            });
                            ui.separator();
                        }
                        1 => {
                            // Editing
                            ui.label(title("Editing", 15.));
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Snap");
                                for (value, name) in GRIDS {
                                    let on = (self.snap - value).abs() < 1e-4;
                                    if ui.add(InkButton::selectable(on, name)).clicked() {
                                        self.snap = value;
                                    }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("New note length");
                                for (value, name) in [
                                    (0.25, "1/16"),
                                    (0.5, "1/8"),
                                    (1., "1/4"),
                                    (2., "1/2"),
                                    (4., "Bar"),
                                ] {
                                    let on = (self.length - value).abs() < 1e-4;
                                    if ui.add(InkButton::selectable(on, name)).clicked() {
                                        self.length = value;
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("New note velocity");
                                velocity_slider(ui, &mut self.velocity, ACCENT);
                                self.velocity = self.velocity.clamp(0.05, 1.);
                                ui.label(format!("{}", (self.velocity * 127.).round() as u8));
                            });
                            ui.separator();

                            let mut prefs = self.producer.studio_prefs();
                            ui.label(title("Suggestions", 15.));
                            let mut on = prefs.autocomplete.contains(&true);
                            if ui
                                .checkbox(&mut on, "Suggest what comes next as I edit")
                                .changed()
                            {
                                prefs.autocomplete = [on; 4];
                            }
                            ui.add_enabled_ui(on, |ui| ui.horizontal_wrapped(|ui| {
                                for (flag, label) in prefs.autocomplete.iter_mut().zip([
                                    "Drums",
                                    "Notes",
                                    "Lyrics",
                                    "Arrangement",
                                ]) {
                                    ui.checkbox(flag, label);
                                }
                            }));
                            label(
                                ui,
                                &format!(
                                    "Only for the clip, tracks or line you are changing. {} asks any time.",
                                    self.key_hint(super::shortcuts::Command::Suggest)
                                ),
                            );
                            self.producer.set_studio_prefs(prefs);
                            ui.separator();
                        }
                        2 => self.edit_keys(ui),
                        3 => {
                            // Accounts
                            ui.label(title("Accounts", 15.));
                            let (provider, _, ready) = self.producer.account_summary();
                            ui.add(
                                Label::new(
                                    RichText::new(format!("Producer   ·   {provider}")).color(DIM),
                                )
                                .truncate(),
                            );
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(ready, InkButton::new("Provider sign-in…"))
                                    .on_disabled_hover_text("Finish this request or review first.")
                                    .clicked()
                                {
                                    menu = Some(ProducerSettings::Account);
                                }
                                cloud = ui.ink_button("Vibe Connect…").clicked();
                                if ui.ink_button("GitHub…").clicked() {
                                    self.history.versions.github_open = true;
                                }
                            });
                            ui.separator();

                            ui.label(title("Producer", 15.));
                            let mut options = self.producer.studio_prefs();
                            let changed = ui
                                .add(switch(
                                    &mut options.producer_listen,
                                    "Let Producer listen to the song",
                                    ACCENT,
                                ))
                                .changed()
                                | ui.add(switch(&mut options.web_research, "Web research", ACCENT))
                                    .changed()
                                | ui.add(switch(
                                    &mut options.expand_work,
                                    "Expand work logs",
                                    ACCENT,
                                ))
                                .changed();
                            if changed {
                                self.producer.set_studio_prefs(options);
                            }
                            ui.separator();
                        }
                        _ => {
                            let (_, _, ready) = self.producer.account_summary();
                            restart = self.update_controls(ui, ready);
                            ui.separator();

                            // About
                            ui.horizontal(|ui| {
                                ui.label(title(concat!("Vibe ", env!("CARGO_PKG_VERSION")), 14.));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.ink_button("Restore defaults").clicked() {
                                        reset_all = true;
                                    }
                                    if ui
                                        .ink_button("Settings folder")
                                        .on_hover_text("~/.vibe")
                                        .clicked()
                                    {
                                        open_settings_item(ctx, false);
                                    }
                                    if ui.ink_button("Licenses").clicked() {
                                        open_settings_item(ctx, true);
                                    }
                                });
                            });
                            ui.add_space(4.);
                            vst_notice(ui);
                        }
                    }
                });
        });
        if restart {
            self.restart_to_update(ctx);
        }
        if reset_all {
            self.producer.set_studio_prefs(StudioPrefs::default());
            self.producer.reset_keys();
            self.apply_prefs();
            self.reset_layout(ctx);
        }
        if !open {
            self.keys.recording = None;
        }
        self.settings_open = open && menu.is_none() && !cloud;
        if menu.is_some() {
            self.show_producer = true;
            self.workspace.browser = false;
            self.producer_settings = menu;
            ctx.request_repaint();
        }
        if cloud && let Err(err) = self.projects.open_cloud() {
            self.error = Some(err.to_string());
        }
    }
}
