use super::*;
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
            let mut spare = width - (4. * 30. + 76. + ZOOM_WIDTH + 5. * gap + 9.);
            let mut fits = |extra: f32| {
                if spare < extra {
                    return false;
                }
                spare -= extra;
                true
            };
            let show_samples = fits(button_width("Samples") + gap);
            let show_heading = fits(text_width("Arrangement", 16.) + gap + 7.);
            let show_range = fits(button_width(&bars) - 30.);
            let show_add = fits(text_width("Add track", 13.) + 42. - 30.);
            let show_import = fits(text_width("Import", 13.) + 42. - 30.);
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
            ui.add_enabled_ui(self.project.tracks.len() < MAX_TRACKS, |ui| {
                let add = control(
                    ui,
                    Icon::Plus,
                    if show_add { "Add track" } else { "" },
                    "Add track",
                    RAISED,
                    FG,
                );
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
                        .add(InkButton::new("Sample library…").leading(Icon::AudioFile, DIM))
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
                shortcut!("Import audio or MIDI  ·  ", "I"),
                Color32::TRANSPARENT,
                DIM,
            )
            .clicked()
            {
                self.queue(Action::Import)
            }
            if show_samples
                && ui
                    .ink_button("Samples")
                    .on_hover_text("Browse and preview the sample library")
                    .clicked()
            {
                self.library.open = true;
            }
            aligned_field(ui, &mut self.project.key, 62., 16, Align::Center)
                .on_hover_text("Song key");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                zoom_controls(ui, &mut self.zoom);
                let range = if show_range {
                    ui.ink_button(bars)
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

// Fixed footprint keeps the timeline controls still from 25% through 1000%.
const ZOOM_READOUT: f32 = 54.;
const ZOOM_GAP: f32 = 2.;
const ZOOM_WIDTH: f32 = 2. * (30. + ZOOM_GAP) + ZOOM_READOUT;

fn zoom_controls(ui: &mut Ui, zoom: &mut f32) {
    let gap = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = ZOOM_GAP;
    let more = control(ui, Icon::ZoomIn, "", "Zoom in", RAISED, FG);
    let (r, hit) = ui.allocate_exact_size(vec2(ZOOM_READOUT, 30.), Sense::click_and_drag());
    ui.spacing_mut().item_spacing.x = gap;
    let less = control(ui, Icon::ZoomOut, "", "Zoom out", RAISED, FG);
    if more.clicked() || less.clicked() {
        *zoom = (*zoom * if more.clicked() { 1.4 } else { 1. / 1.4 }).clamp(ZOOM_MIN, ZOOM_MAX);
    } else if hit.clicked() {
        *zoom = 1.;
    } else if hit.dragged() {
        let speed = if ui.input(|i| i.modifiers.shift) {
            480.
        } else {
            96.
        };
        *zoom = (*zoom * (hit.drag_delta().x / speed).exp2()).clamp(ZOOM_MIN, ZOOM_MAX);
    }
    let p = ui.painter();
    let face = key_face(p, r, &hit, RAISED, false);
    let text = format!("{:.0}%", *zoom * 100.);
    hit.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), format!("Zoom {text}"))
    });
    let g = p.layout_no_wrap(text, bold(13.), FG);
    p.galley(ink_origin(&g, face.center(), Align::Center), g, FG);
    hit.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to zoom · Shift for fine control · Click to reset");
}
