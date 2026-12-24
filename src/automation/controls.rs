use super::*;
use crate::studio::shortcuts::Command;
impl Studio {
    /// Choose the track whose lanes are shown, or the master.
    pub(crate) fn lane_owner(&mut self, ui: &mut Ui) {
        let master = self.lane.master;
        let name = match self.project.tracks.get(self.track) {
            _ if master => "Master",
            Some(t) => &t.name,
            None => return,
        };
        let mut title: String = name.chars().take(14).collect();
        if name.chars().count() > 14 {
            title.push('…');
        }
        let wide = ui.painter().layout_no_wrap(title.clone(), bold(13.), FG);
        if wide.size().x + 2. * ui.spacing().button_padding.x > ui.available_width() {
            title = "Track".into();
        }
        let ink = track_ink(self.lane_color());
        ui.ink_menu_button(RichText::new(title).color(ink), |ui| {
            ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                if ui.ink_selectable(master, "Master").clicked() {
                    self.open_automation(MASTER, Target::Volume);
                    ui.close();
                }
                for i in 0..self.project.tracks.len() {
                    let on = !master && i == self.track;
                    let name = format!("{} {}", i + 1, self.project.tracks[i].name);
                    if ui.ink_selectable(on, name).clicked() {
                        let target = self.lane.target;
                        self.lane.master = false;
                        self.open_automation(i, target);
                        ui.close();
                    }
                }
            });
        });
    }

    pub(super) fn automation_controls(&mut self, ui: &mut Ui) {
        let accent = track_ink(self.lane_color());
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
        // Lane tools start with the bars that are marked, or the whole song.
        let p = &self.project;
        let looped = p.repeat.then_some((p.loop_start, p.loop_end));
        let span = self.selected_range.or(looped);
        let span = span.unwrap_or((0., p.beats()));
        let index = if self.lane.master { MASTER } else { self.track };
        let glow = |t: &Track, target| self.glow.level(Mark::Lane(t.id.0, target)) > 0.;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.),
            Layout::left_to_right(Align::Center),
            |ui| {
                // Keep all six tabs beside the wider grid picker on narrow layouts.
                let narrow = ui.available_width() < 700.;
                ui.spacing_mut().item_spacing.x = if narrow { 2. } else { 4. };
                let text = bold(if narrow { 12. } else { 13. });
                ui.spacing_mut().button_padding.x = 8.;
                learn = self
                    .lane
                    .commands(ui, &mut self.project, index, span, &mut self.status);
                let draw = tool(
                    ui,
                    Icon::Pen,
                    &Command::DrawNotes.tip("Draw the curve by dragging", &self.producer),
                );
                if draw.clicked() {
                    self.lane.pencil ^= true;
                }
                if self.lane.pencil {
                    let under = draw.rect.with_min_y(draw.rect.bottom() - 2.);
                    ui.painter().rect_filled(under, 0., ACCENT);
                }
                if self.lane.master {
                    self.master_lanes = self.project.master_track();
                }
                let t = shown!(self);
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
                            .layout_no_wrap(target.label().into(), text.clone(), FG)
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
                let tabs = padding >= 3. && self.lane.target.basic().is_some();
                let master = self.lane.master;
                if !master {
                    self.lane.pick(ui, t, tabs);
                }
                let shown = match (master, tabs) {
                    (true, _) => 1,
                    (_, true) => 6,
                    _ => 0,
                };
                let padding = if master { 12. } else { padding };
                for target in Target::ALL.into_iter().take(shown) {
                    let selected = target == self.lane.target;
                    let ink = if selected { FG } else { DIM };
                    let p = ui.painter().clone();
                    let label = p.layout_no_wrap(target.label().into(), text.clone(), ink);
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
            self.asked(
                (!self.lane.master).then_some(self.track),
                self.lane.target,
                Ask::Learn,
            );
        }
    }
}
