//! Align transport and project actions on one baseline at every window width.
use super::*;

const STRIP: f32 = 422.;
const KEY: f32 = 38.;
const STEP: f32 = 42.;

fn divider(p: &Painter, at: Pos2) {
    line(p, at - vec2(0., 9.), at + vec2(0., 9.), BORDER);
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
    p.galley(
        ink_origin(&text, face.center() - vec2(8., 0.), Align::Center),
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

fn position(beat: f32) -> String {
    format!(
        "{:03}.{}.{}",
        beat as u32 / 4 + 1,
        beat as u32 % 4 + 1,
        (beat.fract() * 4.) as u32 + 1
    )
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
            ui.set_width(224.);
            ui.spacing_mut().item_spacing.y = 2.;
            if action_item(ui, "Projects…", shortcut!("", "Shift+O")) {
                self.projects.open = true;
                ui.close();
            }
            ui.separator();
            for (name, shortcut, a) in [
                ("New project", shortcut!("", "N"), Action::New),
                ("Open…", shortcut!("", "O"), Action::Open),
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
        for (i, (glyph, hint, fill, ink)) in keys.into_iter().enumerate() {
            let at = c + vec2(6. + KEY / 2. + STEP * i as f32, 0.);
            let key = Rect::from_center_size(at, vec2(KEY, 34.));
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
        let clock = Rect::from_center_size(c + vec2(222., 0.), vec2(100., 34.));
        centered_text(
            &p,
            clock.center(),
            &position(self.cursor_beat()),
            bold(17.5),
            AMBER,
        );
        ui.interact(clock, ui.id().with("position"), Sense::hover())
            .on_hover_text("Bar · beat · sixteenth");
        divider(&p, c + vec2(272., 0.));
        tempo(
            ui,
            Rect::from_center_size(c + vec2(322., 0.), vec2(94., 30.)),
            &mut self.project.bpm,
        );
        divider(&p, c + vec2(372., 0.));
        centered_text(&p, c + vec2(396., 0.), "4/4", bold(15.5), DIM);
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
                self.wordmark
                    .draw(ui, self.playing.then_some((self.beat, self.peak)));
                ui.add_space(5.);
                self.file_menu(ui);
                let (line, _) = ui.allocate_exact_size(vec2(7., 22.), Sense::hover());
                divider(ui.painter(), line.center());
                let width = (ui.available_width() - 68.).clamp(66., 220.);
                let id = ui.id().with("project-name");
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
                ui.spacing_mut().item_spacing.x = 8.;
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
