use super::*;
impl Studio {
    pub(super) fn automation_controls(&mut self, ui: &mut Ui) {
        let accent = tint(self.project.tracks[self.track].tint, color(self.track));
        let capture_grid = self.capture_target("automation-grid");
        for (mode, key) in [
            ("parameters", "capture parameters"),
            ("lane-tools", "capture tools"),
        ] {
            if self.capture_target(mode) {
                ui.data_mut(|d| d.insert_temp(Id::new(key), true));
            }
        }
        let proposed = self
            .producer
            .preview()
            .and_then(|p| p.tracks.get(self.track));
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let tabs = ui.available_width() >= 615. && self.lane.target.basic().is_some();
                ui.spacing_mut().button_padding.x = if tabs { 4. } else { 8. };
                self.lane
                    .commands(ui, &mut self.project, self.track, &mut self.status);
                let t = &mut self.project.tracks[self.track];
                if self.lane.selected(t).is_none() {
                    self.lane.selection = None;
                }
                self.lane.pick(ui, t, tabs);
                for target in Target::ALL.into_iter().take(if tabs { 6 } else { 0 }) {
                    let selected = target == self.lane.target;
                    let hit = ui.add(
                        InkButton::new(title(target.label(), 13.).color(if selected {
                            FG
                        } else {
                            DIM
                        }))
                        .fill(if selected {
                            PANEL.lerp_to_gamma(accent, 0.22)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE),
                    );
                    let lane = t.automation.lane(target);
                    let changed = proposed.is_some_and(|t| t.automation.lane(target) != lane);
                    if lane.is_some() || changed {
                        let y = hit.rect.bottom() - 1.;
                        let tint = if changed {
                            VIOLET.lerp_to_gamma(FG, 0.28)
                        } else if lane.is_some_and(|l| l.bypass) {
                            DIM
                        } else {
                            accent
                        };
                        ui.painter().line_segment(
                            [
                                pos2(hit.rect.left() + 7., y),
                                pos2(hit.rect.right() - 7., y),
                            ],
                            Stroke::new(1.5_f32, tint),
                        );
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
                    crate::editor::menu::snap_spacing(
                        ui,
                        &mut self.snap,
                        Some("Grid spacing"),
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
    }
}
