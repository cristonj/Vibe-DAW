use super::*;
use crate::studio::shortcuts::Command;
impl Studio {
    pub(super) fn arrangement_header(
        &mut self,
        ui: &mut Ui,
        meter: &MeterMap,
        range_state: &mut lanes::Range,
    ) {
        ui.horizontal(|ui| {
            let mut first = meter.bar_at(self.project.loop_start);
            let mut last = meter.bar_before(self.project.loop_end);
            let bars = match self.selected_range {
                Some((a, b)) => format!("Selected {} – {}", meter.bar_at(a), meter.bar_before(b)),
                None => format!("Bars {first} – {last}"),
            };
            let width = ui.available_width();
            if width < 540. {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.spacing_mut().button_padding.x = 7.;
            }
            // Reserve all eight controls before adding labels. The time range
            // can grow by several digits and the Producer can resize independently.
            let text_width = |s: &str, size| {
                ui.painter()
                    .layout_no_wrap(s.into(), bold(size), FG)
                    .size()
                    .x
            };
            let gap = ui.spacing().item_spacing.x;
            let button_width = |s: &str| text_width(s, 13.) + 2. * ui.spacing().button_padding.x;
            let mut spare = width - (4. * 30. + 76. + zoom::ZOOM_WIDTH + 5. * gap + 9.);
            let mut fits = |extra: f32| {
                if spare < extra {
                    return false;
                }
                spare -= extra;
                true
            };
            let show_follow = fits(button_width("Follow") + gap);
            let show_samples = fits(button_width("Browser") + gap);
            let show_heading = fits(text_width("Arrangement", 16.) + gap + 7.);
            let show_range = fits(button_width(&bars) + 15. - 30.);
            let show_add = fits(text_width("Add track", 13.) + 56. - 30.);
            let show_import = fits(text_width("Import", 13.) + 42. - 30.);
            let show_grid = fits(80. + gap);
            let hidden = self.panes.tracks_hidden;
            let hint = if hidden {
                "Show track headers"
            } else {
                "Hide track headers"
            };
            if tool(ui, Icon::Tracks, hint).clicked() {
                self.panes.tracks_hidden = !hidden;
                toggle_sound(ui.ctx(), hidden);
                ui.ctx().request_repaint();
            }
            if show_heading {
                ui.label(title("Arrangement", 16.));
                ui.add_space(7.);
            }
            let import_hint = Command::Import.tip("Import audio or MIDI", &self.producer);
            let add_hint = Command::AddTrack.tip("Add track", &self.producer);
            ui.add_enabled_ui(self.project.tracks.len() < MAX_TRACKS, |ui| {
                let add = menu_control(
                    ui,
                    Icon::Plus,
                    if show_add { "Add track" } else { "" },
                    &add_hint,
                    RAISED,
                    FG,
                );
                if ui
                    .data_mut(|d| d.remove_temp::<bool>(Id::new("add track")))
                    .is_some()
                {
                    Popup::open_id(ui.ctx(), Popup::default_response_id(&add));
                }
                Popup::menu(&add).show(|ui| {
                    for sound in Sound::SYNTHS {
                        let row =
                            InkButton::new(sound.name()).leading(Icon::Instrument(sound), DIM);
                        if ui.add(row).clicked() {
                            self.add_track(sound);
                            ui.close()
                        }
                    }
                    if ui
                        .add(InkButton::new("Browser…").leading(Icon::AudioFile, DIM))
                        .clicked()
                    {
                        self.library.open = true;
                        ui.close();
                    }
                    if ui
                        .add(InkButton::new("Import recording…").leading(Icon::Import, DIM))
                        .clicked()
                    {
                        self.queue(Action::Import);
                        ui.close()
                    }
                });
            })
            .response
            .on_disabled_hover_text(format!("Maximum {MAX_TRACKS} tracks per project"));
            if control(
                ui,
                Icon::Import,
                if show_import { "Import" } else { "" },
                &import_hint,
                RAISED,
                FG,
            )
            .clicked()
            {
                self.queue(Action::Import)
            }
            if show_samples
                && ui
                    .add(
                        InkButton::selectable(self.library.open, "Browser")
                            .frame_when_inactive(true),
                    )
                    .on_hover_text("Browse sounds, files, projects and presets")
                    .clicked()
            {
                self.library.open = !self.library.open;
            }
            aligned_field(ui, &mut self.project.key, 62., 16, Align::Center)
                .on_hover_text("Song key");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.timeline_zoom(ui, width - 10.);
                if show_grid {
                    let label = self.arrange_grid().label();
                    let tip = "Grid for clips · Hold Shift while dragging to ignore it";
                    let same = Some("Same as editor");
                    menu::grid_choice(ui, &mut self.panes.arrange_grid, &label, same, tip, false);
                }
                if show_follow {
                    let tip = match self.follow_mode {
                        FollowMode::Center => {
                            "Follow · Center playhead (Right-click to switch to Page scroll)"
                        }
                        FollowMode::Page => {
                            "Follow · Page scroll (Right-click to switch to Center playhead)"
                        }
                    };
                    let hit = ui
                        .add(InkButton::selectable(self.follow, "Follow").frame_when_inactive(true))
                        .on_hover_text(tip);
                    if hit.clicked() {
                        self.follow = !self.follow;
                    }
                    crate::skin::context_menu(&hit, |ui| {
                        for (mode, name) in [
                            (FollowMode::Center, "Center playhead"),
                            (FollowMode::Page, "Page scroll"),
                        ] {
                            if ui.ink_selectable(self.follow_mode == mode, name).clicked() {
                                self.follow_mode = mode;
                                self.follow = true;
                                ui.close();
                            }
                        }
                    });
                }
                let range = if show_range {
                    ui.add(InkButton::new(bars).dropdown())
                } else {
                    tool(ui, Icon::Loop, &format!("{bars} · Loop and swing"))
                };
                Popup::menu(&range).show(|ui| {
                    if let Some((a, b)) = self.selected_range {
                        if menu::clicked(ui, "Loop selected bars") {
                            self.arrange_edit(|p| crate::edit::set_loop(p, a, b, true));
                        }
                        if menu::clicked(ui, "Clear selection") {
                            self.selected_range = None;
                        }
                    } else {
                        label(ui, "Drag the bottom of the ruler to loop bars");
                    }
                    context::submenu(ui, "Time selection and song tools", |ui| {
                        range_state.menu(ui, self)
                    });
                    ui.add(switch(&mut self.project.repeat, "Loop playback", MINT));
                    ui.horizontal(|ui| {
                        label(ui, "Bars");
                        let mut change =
                            ui.add(DragValue::new(&mut first).range(1..=last)).changed();
                        label(ui, "to");
                        change |= ui
                            .add(
                                DragValue::new(&mut last)
                                    .range(first..=meter.bar_before(MAX_BEATS)),
                            )
                            .changed();
                        if change {
                            self.selected_range = None;
                            self.project.loop_start = meter.bar_start(first);
                            self.project.loop_end = meter.bar_end(last);
                        }
                    });
                    if ui.ink_button("Fit whole song").clicked() {
                        self.selected_range = None;
                        self.project.loop_start = 0.;
                        self.project.loop_end =
                            meter.bar_end(meter.bar_before(self.project.beats()));
                        ui.close()
                    }
                    let mut swing = self.project.swing * 100.;
                    inspector(ui, "Swing %", &mut swing, 0.0..=100., 0.3);
                    if (swing / 100. - self.project.swing).abs() > 0.0001 {
                        self.project.swing = swing / 100.
                    }
                });
            });
        });
    }
}
