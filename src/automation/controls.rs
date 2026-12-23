use super::*;
impl Studio {
    pub(super) fn automation_controls(&mut self, ui: &mut Ui) {
        let accent = track_ink(tint(
            self.project.tracks[self.track].tint,
            color(self.track),
        ));
        let capture_grid = self.capture_target("automation-grid");
        for (mode, key) in [
            ("parameters", "capture parameters"),
            ("lane-tools", "capture tools"),
        ] {
            if self.capture_target(mode) {
                ui.data_mut(|d| d.insert_temp(Id::new(key), true));
            }
        }
        let mut learn = false;
        let glow = |t: &Track, target| self.glow.level(Mark::Lane(t.id.0, target)) > 0.;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.),
            Layout::left_to_right(Align::Center),
            |ui| {
                // Keep all six tabs beside the wider grid picker on narrow layouts.
                ui.spacing_mut().item_spacing.x = if ui.available_width() < 700. { 2. } else { 4. };
                ui.spacing_mut().button_padding.x = 8.;
                learn = self
                    .lane
                    .commands(ui, &mut self.project, self.track, &mut self.status);
                let t = &mut self.project.tracks[self.track];
                if self.lane.selected(t).is_none() {
                    self.lane.selection = None;
                }
                // Measure the real font at this DPI. Reserve More, grid, bypass,
                // clear and their gaps before distributing the remaining space.
                let labels: f32 = Target::ALL
                    .into_iter()
                    .take(6)
                    .map(|target| {
                        ui.painter()
                            .layout_no_wrap(target.label().into(), bold(13.), FG)
                            .size()
                            .x
                    })
                    .sum();
                let bypass =
                    ui.painter()
                        .layout_no_wrap("Bypass".into(), FontId::proportional(13.), FG);
                let reserved = 81.
                    + 63.
                    + 39.
                    + bypass.size().x
                    + 30.
                    + 5.
                    + 11. * ui.spacing().item_spacing.x;
                let padding = ((ui.available_width() - reserved - labels) / 12.).floor();
                let tabs = padding >= 4. && self.lane.target.basic().is_some();
                self.lane.pick(ui, t, tabs);
                for target in Target::ALL.into_iter().take(if tabs { 6 } else { 0 }) {
                    let selected = target == self.lane.target;
                    let ink = if selected { FG } else { DIM };
                    let p = ui.painter().clone();
                    let label = p.layout_no_wrap(target.label().into(), bold(13.), ink);
                    let size = vec2(label.size().x + 2. * padding.min(12.), 28.);
                    let (r, hit) = ui.allocate_exact_size(size, Sense::click());
                    hit.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            ui.is_enabled(),
                            selected,
                            target.label(),
                        )
                    });
                    let face = if selected {
                        raised(
                            &p,
                            r,
                            CornerRadius::same(6),
                            RAISED.lerp_to_gamma(accent, 0.18),
                            hit.is_pointer_button_down_on(),
                        )
                    } else {
                        quiet_face(&p, r, &hit, false)
                    };
                    p.galley(ink_origin(&label, face.center(), Align::Center), label, ink);
                    let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
                    let lane = t.automation.lane(target);
                    let changed = glow(t, target);
                    if lane.is_some() || changed {
                        let tint = if changed {
                            VIOLET.lerp_to_gamma(FG, 0.28)
                        } else if lane.is_some_and(|l| l.bypass) {
                            DIM
                        } else {
                            accent
                        };
                        // A dot beside the name says this lane has points.
                        let at = face.right_center() - vec2(padding.min(12.) * 0.5, 0.);
                        ui.painter().circle_filled(at, 2., tint);
                    }
                    if hit.clicked() {
                        self.lane.target = target;
                        self.lane.selection = None;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let target = self.lane.target;
                    let lane = t.automation.lane(target);
                    let mut bypass = lane.is_some_and(|l| l.bypass);
                    let enabled = lane.is_some();
                    ui.add_enabled_ui(enabled, |ui| {
                        if tool(ui, Icon::Trash, "Clear this lane").clicked() {
                            t.automation.clear(target);
                            self.lane.selection = None;
                        }
                        if ui
                            .add(switch(&mut bypass, "Bypass", AMBER))
                            .on_hover_text(
                                "Hear the static mixer setting without removing the points",
                            )
                            .changed()
                        {
                            t.automation.lane_mut(target).bypass = bypass;
                        }
                    });
                    ui.add_space(5.);
                    crate::editor::menu::grid_menu(
                        ui,
                        &mut self.snap,
                        "Grid spacing",
                        capture_grid,
                    );
                    if ui.available_width() > 172.
                        && let Some(i) = self.lane.selected(t)
                    {
                        let mut point = t.automation.lane(target).unwrap().points[i];
                        let speed = match target {
                            Target::Volume => 0.1,
                            Target::Cutoff => 10.,
                            _ => 0.01,
                        };
                        if ui
                            .add(
                                DragValue::new(&mut point.value)
                                    .range(target.range())
                                    .speed(speed)
                                    .clamp_existing_to_range(false)
                                    .max_decimals(3),
                            )
                            .changed()
                        {
                            self.lane.move_point(t, point);
                        }
                        label(ui, "Point value");
                    }
                });
            },
        );
        if learn {
            self.asked(Some(self.track), self.lane.target, Ask::Learn);
        }
    }
}
