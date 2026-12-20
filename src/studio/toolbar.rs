//! Align transport and project actions on one baseline at every window width.
use super::*;

const STRIP: f32 = 450.;
const KEY: f32 = 34.;
const STEP: f32 = 38.;

fn divider(p: &Painter, at: Pos2) {
    line(p, at - vec2(0., 9.), at + vec2(0., 9.), BORDER);
}

fn meter_label(ui: &mut Ui, label: &str, heading: bool) {
    let (font, ink) = if heading {
        (bold(15.), FG)
    } else {
        (FontId::proportional(12.), DIM)
    };
    let g = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let (r, hit) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter()
        .galley(ink_origin(&g, r.left_center(), Align::Min), g, ink);
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), label));
}

fn menu_trigger(ui: &mut Ui, label: &str, width: f32, raised: bool) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(width, 30.), Sense::click());
    let p = ui.painter();
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&hit));
    let face = if raised {
        key_face(p, r, &hit, RAISED, open)
    } else {
        quiet_face(p, r, &hit, open)
    };
    let text = p.layout_no_wrap(label.into(), bold(13.5), FG);
    let at = face.center() + vec2((text.mesh_bounds.width() + 8.) * 0.5, 0.);
    // Let descenders hang below the optical line shared with the chevron.
    let cap = p.layout_no_wrap("H".into(), bold(13.5), FG);
    let hang = (text.mesh_bounds.bottom() - cap.mesh_bounds.bottom()).clamp(0., 2.5) * 0.4;
    p.galley(
        ink_origin(&text, face.center() + vec2(-8., hang), Align::Center),
        text,
        FG,
    );
    p.add(Shape::line(
        vec![at - vec2(3.5, 1.5), at + vec2(0., 2.), at + vec2(3.5, -1.5)],
        Stroke::new(1.5_f32, DIM),
    ));
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

fn action_item(ui: &mut Ui, title: &str, shortcut: &str) -> bool {
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 29.), Sense::click());
    let face = quiet_face(ui.painter(), r, &hit, false);
    let p = ui.painter();
    for (label, size, color, align, x) in [
        (title, 14., FG, Align::Min, face.left() + 10.),
        (shortcut, 12.5, DIM, Align::Max, face.right() - 10.),
    ] {
        let g = p.layout_no_wrap(label.into(), FontId::proportional(size), color);
        if g.mesh_bounds.is_positive() {
            p.galley(ink_origin(&g, pos2(x, face.center().y), align), g, color);
        }
    }
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), title));
    hit.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn tempo(ui: &mut Ui, r: Rect, bpm: &mut f32) {
    let mut cell = ui.new_child(
        UiBuilder::new()
            .id_salt("tempo")
            .max_rect(r)
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    cell.set_clip_rect(ui.clip_rect().intersect(r));
    let editing = cell.memory(|m| m.has_focus(cell.next_auto_id()));
    cell.spacing_mut().interact_size = r.size();
    cell.spacing_mut().button_padding = vec2(3., 2.);
    // Let DragValue own keyboard selection, parsing, fine drag and accessibility.
    // In display mode align the digits and unit to the same optical axis as the clock.
    if !editing {
        cell.set_opacity(0.);
    }
    let hit = cell.add(
        DragValue::new(bpm)
            .speed(0.25)
            .range(30.0..=300.)
            .max_decimals(2)
            .update_while_editing(false),
    );
    if !editing {
        let p = ui.painter();
        quiet_face(p, r, &hit, false);
        let s = format!("{bpm:.2}");
        let s = s.strip_suffix('0').unwrap_or(&s);
        let g = p.layout_no_wrap(s.into(), bold(15.5), FG);
        let unit = p.layout_no_wrap("BPM".into(), bold(11.5), DIM);
        let left = r.center().x - (g.mesh_bounds.width() + unit.mesh_bounds.width() + 5.) * 0.5;
        let number_x = left - g.mesh_bounds.left();
        let label_x = left + g.mesh_bounds.width() + 5. - unit.mesh_bounds.left();
        p.galley(
            pos2(number_x, r.center().y - g.mesh_bounds.center().y),
            g,
            FG,
        );
        p.galley(
            pos2(label_x, r.center().y - unit.mesh_bounds.center().y),
            unit,
            DIM,
        );
    }
    hit.on_hover_text("Tempo in BPM · Drag or click to type");
}

impl Studio {
    fn file_menu(&mut self, ui: &mut Ui) {
        let hit = menu_trigger(ui, "File", 54., false);
        self.capture_menu(&hit, "file");
        Popup::menu(&hit).gap(6.).show(|ui| {
            ui.set_width(241.);
            ui.spacing_mut().item_spacing.y = 2.;
            if action_item(ui, "Threads…", shortcut!("", "P")) {
                self.open_threads();
                ui.close();
            }
            if action_item(ui, "Projects…", shortcut!("", "Shift+O")) {
                self.projects.open = true;
                ui.close();
            }
            ui.separator();
            for (name, shortcut, a) in [
                ("New project", shortcut!("", "N"), Action::New),
                ("Open…", shortcut!("", "O"), Action::Open),
                ("Fork project", shortcut!("", "Shift+N"), Action::Fork),
                ("Close project", shortcut!("", "W"), Action::CloseProject),
                ("Save", shortcut!("", "S"), Action::Save),
                ("Save as…", shortcut!("", "Shift+S"), Action::SaveAs),
                ("Import audio or MIDI…", shortcut!("", "I"), Action::Import),
                ("Open demo", "", Action::Demo),
            ] {
                if matches!(a, Action::Save | Action::Import) {
                    ui.separator();
                }
                if action_item(ui, name, shortcut) {
                    self.queue(a);
                    ui.close();
                }
            }
            ui.separator();
            if action_item(ui, "Control sounds…", "") {
                self.sounds.open = true;
                ui.close();
            }
            #[cfg(windows)]
            if matches!(self.pin, taskbar::Pin::Idle) {
                ui.separator();
                if action_item(ui, "Pin to taskbar…", "") {
                    self.pin = taskbar::Pin::new(true);
                    ui.close();
                }
            }
            ui.separator();
            if action_item(ui, "Credits", "") {
                self.credits = true;
                ui.close();
            }
        });
    }
    fn export_menu(&mut self, ui: &mut Ui) {
        let hit = menu_trigger(ui, "Export", 78., true);
        self.capture_menu(&hit, "export");
        Popup::menu(&hit).gap(6.).show(|ui| {
            ui.set_width(211.);
            ui.spacing_mut().item_spacing.y = 2.;
            if action_item(ui, "WAV · 48 kHz stereo", shortcut!("", "E")) {
                self.queue(Action::Wav);
                ui.close();
            }
            if action_item(ui, "MIDI · All notes", "") {
                self.queue(Action::Midi);
                ui.close();
            }
        });
    }
    fn capture_menu(&self, hit: &Response, name: &str) {
        if self.capture_target(name) {
            Popup::open_id(&hit.ctx, Popup::default_response_id(hit));
        }
    }
    pub(crate) fn transport_meter(&self) -> &MeterMap {
        if self.auditioning
            && let Some(preview) = self.producer.preview()
        {
            return &preview.meter;
        }
        &self.project.meter
    }
    fn meter_picker(&mut self, ui: &mut Ui, rect: Rect) {
        let cursor = self.cursor_beat();
        let meter = &self.project.meter;
        let current = self.transport_meter().signature_at(cursor);
        if self.auditioning && self.transport_meter() != meter {
            centered_text(
                ui.painter(),
                rect.center(),
                &current.to_string(),
                bold(15.5),
                PINK,
            );
            ui.interact(rect, ui.id().with("preview meter"), Sense::hover())
                .on_hover_text("Proposed time signature · Stop the preview to edit");
            return;
        }
        let last = meter.bar_before(MAX_BEATS);
        let bar = meter.bar_at(cursor).min(last);
        let hit = ui.interact(rect, ui.id().with("meter"), Sense::click());
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&hit));
        let face = quiet_face(ui.painter(), rect, &hit, open);
        centered_text(
            ui.painter(),
            face.center(),
            &current.to_string(),
            bold(15.5),
            if open || hit.hovered() { FG } else { DIM },
        );
        hit.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                format!("Time signature {current}"),
            )
        });
        let hit = hit
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Time signature · Edit from this bar or choose another");
        let draft = hit.id.with("draft");
        // Freeze the target bar while the transport keeps playing.
        if hit.clicked() {
            ui.data_mut(|d| d.remove::<(u32, Signature)>(draft));
        }
        self.capture_menu(&hit, "meter");
        Popup::menu(&hit)
            .gap(18.)
            .frame(Frame::popup(ui.style()).inner_margin(11))
            .style(|style: &mut Style| {
                style.spacing.button_padding = vec2(9., 4.);
                style.spacing.interact_size = vec2(44., 28.);
                style.visuals.widgets.inactive.weak_bg_fill = RAISED;
            })
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let (mut bar, mut sig) = ui.data(|d| d.get_temp(draft)).unwrap_or((bar, current));
                let meter = &self.project.meter;
                ui.set_width(276.);
                ui.spacing_mut().item_spacing = vec2(5., 8.);
                ui.horizontal(|ui| {
                    meter_label(ui, "Time signature", true);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                DragValue::new(&mut bar)
                                    .range(1..=last)
                                    .speed(0.1)
                                    .update_while_editing(false),
                            )
                            .on_hover_text("First bar of the new time signature")
                            .changed()
                        {
                            sig = meter.signature_at(meter.bar_start(bar));
                        }
                        meter_label(ui, "From bar", false);
                    });
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 4.;
                    let width = (ui.available_width() - 5. * ui.spacing().item_spacing.x) / 6.;
                    for (n, d) in [(3, 4), (4, 4), (5, 4), (6, 8), (7, 8), (12, 8)] {
                        let value = Signature::new(n, d);
                        if ui
                            .add(
                                InkButton::selectable(sig == value, value.to_string())
                                    .min_size(vec2(width, 28.)),
                            )
                            .clicked()
                        {
                            sig = value;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    meter_label(ui, "Beats", false);
                    ui.add(
                        DragValue::new(&mut sig.numerator)
                            .range(1..=32)
                            .speed(0.1)
                            .update_while_editing(false),
                    );
                    ui.add_space(5.);
                    meter_label(ui, "Unit", false);
                    ui.spacing_mut().button_padding.x = 4.;
                    let width = (ui.available_width() - 4. * ui.spacing().item_spacing.x) / 5.;
                    for den in [1, 2, 4, 8, 16] {
                        if ui
                            .add(
                                InkButton::selectable(sig.denominator == den, den.to_string())
                                    .min_size(vec2(width, 28.)),
                            )
                            .clicked()
                        {
                            sig.denominator = den;
                        }
                    }
                });
                meter_label(ui, "Clips and cues keep their original timing.", false);
                let mut edit = None;
                let markers = meter.changes();
                let marker = markers.binary_search_by_key(&bar, |m| m.bar).is_ok();
                ui.horizontal(|ui| {
                    if bar > 1 && marker && ui.ink_button("Remove change").clicked() {
                        edit = Some(None);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, &format!("Apply {sig}"), VIOLET).clicked() {
                            edit = Some(Some(sig));
                        }
                    });
                });
                if markers.len() > 1 {
                    ui.separator();
                    meter_label(ui, "Signature changes", false);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ScrollArea::vertical().max_height(118.).show_rows(
                        ui,
                        28.,
                        markers.len(),
                        |ui, rows| {
                            for change in &markers[rows] {
                                let row = InkButton::selectable(
                                    change.bar == bar,
                                    format!("Bar {}", change.bar),
                                )
                                .right_text(change.signature.to_string())
                                .min_size(vec2(ui.available_width() - 10., 28.));
                                if ui.add(row).clicked() {
                                    bar = change.bar;
                                    sig = change.signature;
                                }
                            }
                        },
                    );
                }
                ui.data_mut(|d| d.insert_temp(draft, (bar, sig)));
                if let Some(signature) = edit {
                    if let Err(err) = self.project.set_meter(bar, signature) {
                        self.error = Some(err.to_string());
                    }
                    ui.close();
                }
            });
    }
    fn transport(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect(
            r,
            9.,
            BASE,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        let c = r.left_center();
        let repeat = self.project.repeat;
        let keys = [
            (Icon::Start, "Return to the beginning", RAISED, FG),
            (Icon::Stop, "Stop · Home", RAISED, FG),
            (
                if self.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                "Play or pause · Space",
                MINT,
                BASE,
            ),
            (
                Icon::Loop,
                "Loop selected bars",
                if repeat { VIOLET } else { RAISED },
                if repeat { BASE } else { DIM },
            ),
        ];
        let slot = |i: usize| {
            let at = c + vec2(6. + KEY / 2. + STEP * i as f32, 0.);
            Rect::from_center_size(at, vec2(KEY, 34.))
        };
        for (i, (glyph, hint, fill, ink)) in keys.into_iter().enumerate() {
            if i == 3 {
                self.record_button(ui, slot(3));
            }
            let key = slot(if i == 3 { 4 } else { i });
            let hit = ui
                .interact(key, ui.id().with(("transport", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let face = key_face(&p, key, &hit, fill, false);
            icon(&p, face.center(), glyph, ink);
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint));
            if hit.on_hover_text(hint).clicked() {
                if matches!(glyph, Icon::Loop) {
                    toggle_sound(ui.ctx(), !repeat);
                }
                match glyph {
                    Icon::Start => self.seek(0.),
                    Icon::Stop => self.stop(),
                    Icon::Play | Icon::Pause => self.play(),
                    Icon::Loop => self.project.repeat = !repeat,
                    _ => unreachable!(),
                }
            }
        }
        let clock = Rect::from_center_size(c + vec2(242., 0.), vec2(100., 34.));
        let time = self.transport_meter().position(self.cursor_beat());
        centered_text(
            &p,
            clock.center(),
            &time,
            bold(if time.len() > 9 { 14. } else { 17.5 }),
            AMBER,
        );
        ui.interact(clock, ui.id().with("position"), Sense::hover())
            .on_hover_text("Bar · beat · sixteenth");
        divider(&p, c + vec2(292., 0.));
        tempo(
            ui,
            Rect::from_center_size(c + vec2(342., 0.), vec2(94., 30.)),
            &mut self.project.bpm,
        );
        divider(&p, c + vec2(392., 0.));
        self.meter_picker(
            ui,
            Rect::from_center_size(c + vec2(420., 0.), vec2(50., 30.)),
        );
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let outer = ui.max_rect();
        // At minimum width use the free room on the actions side for the project title.
        let axis = outer.center().x.max(outer.left() + 304. + STRIP / 2.);
        let strip = Rect::from_center_size(pos2(axis, outer.center().y), vec2(STRIP, 42.));
        let left = Rect::from_min_max(
            outer.min,
            strip.left_center() + vec2(-10., outer.height() / 2.),
        );
        let right = Rect::from_min_max(
            strip.right_center() + vec2(10., -outer.height() / 2.),
            outer.max,
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(left)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                let music = self.playing.then(|| {
                    let meter = self.transport_meter();
                    let offset = self.beat - meter.bar_start(meter.bar_at(self.beat));
                    (offset, self.peak)
                });
                self.wordmark.draw(ui, music);
                ui.add_space(5.);
                self.file_menu(ui);
                let (line, _) = ui.allocate_exact_size(vec2(7., 22.), Sense::hover());
                divider(ui.painter(), line.center());
                let width = (ui.available_width() - 68.).clamp(66., 220.);
                let id = ui.id().with(("project-name", self.workspace.id));
                let editing = ui.memory(|m| m.has_focus(id));
                let name = ui
                    .scope(|ui| {
                        if !editing {
                            ui.set_opacity(0.);
                        }
                        ui.add(
                            TextEdit::singleline(&mut self.project.name)
                                .id(id)
                                .font(bold(14.))
                                .frame(false)
                                .margin(Margin {
                                    left: 4,
                                    right: 4,
                                    top: 3,
                                    bottom: 7,
                                })
                                .char_limit(60)
                                .desired_width(width - 8.)
                                .hint_text("Untitled")
                                .text_color(FG),
                        )
                    })
                    .inner;
                if !editing {
                    let (label, color) = if self.project.name.trim().is_empty() {
                        ("Untitled", DIM)
                    } else {
                        (self.project.name.as_str(), FG)
                    };
                    let mut job =
                        text::LayoutJob::simple_singleline(label.into(), bold(14.), color);
                    job.wrap = text::TextWrapping::truncate_at_width(width - 8.);
                    let g = ui.painter().layout_job(job);
                    let origin = ink_origin(
                        &g,
                        pos2(name.rect.left() + 4., outer.center().y),
                        Align::Min,
                    );
                    ui.painter().galley(origin, g, color);
                }
                if name.hovered() || name.has_focus() {
                    ui.painter().rect_stroke(
                        name.rect,
                        5.,
                        Stroke::new(1.0_f32, if name.has_focus() { VIOLET } else { BORDER }),
                        StrokeKind::Inside,
                    );
                }
                name.on_hover_text(format!("Rename project · {}", self.project.name));
                ui.add_space((ui.available_width() - 64.).max(0.));
                ui.add_enabled_ui(self.history.can_undo(), |ui| {
                    if tool(ui, Icon::Undo, shortcut!("Undo · ", "Z")).clicked() {
                        self.queue(Action::Undo)
                    }
                });
                ui.add_enabled_ui(self.history.can_redo(), |ui| {
                    if tool(ui, Icon::Redo, shortcut!("Redo · ", "Y")).clicked() {
                        self.queue(Action::Redo)
                    }
                });
            },
        );
        self.transport(ui, strip);
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(right)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = if right.width() < 217. { 5. } else { 8. };
                let (r, hit) = ui.allocate_exact_size(vec2(32., 30.), Sense::click());
                let face = quiet_face(ui.painter(), r, &hit, self.show_producer);
                icon(
                    ui.painter(),
                    face.center(),
                    Icon::Panel,
                    if self.show_producer {
                        VIOLET.lerp_to_gamma(FG, 0.22)
                    } else {
                        DIM
                    },
                );
                hit.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "Toggle Producer")
                });
                if hit
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Toggle Producer")
                    .clicked()
                {
                    self.show_producer = !self.show_producer;
                }
                let (line, _) = ui.allocate_exact_size(vec2(5., 22.), Sense::hover());
                divider(ui.painter(), line.center());
                self.export_menu(ui);
                if control(
                    ui,
                    Icon::Save,
                    "Save",
                    shortcut!("Save project · ", "S"),
                    Color32::TRANSPARENT,
                    if self.dirty { AMBER } else { FG },
                )
                .clicked()
                {
                    self.queue(Action::Save)
                }
            },
        );
    }
}
