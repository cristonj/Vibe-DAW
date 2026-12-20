//! A track-level envelope editor. Horizontal positions and snapping share the
//! arrangement's quarter-note clock, including through changes of meter.
use crate::{model::*, skin::*, studio::*};
use AutomationPoint as Point;
use AutomationTarget as Target;
use eframe::egui::*;

impl Target {
    fn format(self, value: f32) -> String {
        match self {
            Self::Volume if value <= -60. => "Off".into(),
            Self::Volume => format!("{value:.1} dB"),
            Self::Pan if value.abs() < 0.005 => "Center".into(),
            Self::Pan => format!(
                "{} {:.0}",
                if value < 0. { "L" } else { "R" },
                value.abs() * 100.
            ),
            Self::Cutoff if value >= 1000. => format!("{:.1} kHz", value / 1000.),
            Self::Cutoff => format!("{value:.0} Hz"),
            _ => format!("{:.0}%", value * 100.),
        }
    }

    fn ticks(self) -> &'static [f32] {
        match self {
            Self::Volume => &[12., 0., -12., -24., -36., -48., -60.],
            Self::Pan => &[1., 0.5, 0., -0.5, -1.],
            Self::Cutoff => &[20_000., 5000., 1000., 200., 40.],
            _ => &[1., 0.75, 0.5, 0.25, 0.],
        }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct LaneEditor {
    target: Target,
    #[serde(skip)]
    selection: Option<(u64, Target, Point)>,
    #[serde(skip)]
    grab: Vec2,
    pub(crate) offset: f32,
}

impl LaneEditor {
    fn select(&mut self, t: &Track, point: Point) {
        self.selection = Some((t.channel_id(), self.target, point));
    }

    fn selected(&self, t: &Track) -> Option<usize> {
        let (id, target, p) = self.selection?;
        if id != t.channel_id() || target != self.target {
            return None;
        }
        let points = &t.automation.lane(target)?.points;
        let i = points.partition_point(|k| k.beat < p.beat);
        (points.get(i) == Some(&p)).then_some(i)
    }

    fn insert(&mut self, t: &mut Track, p: Point) -> bool {
        let initial = self.target.base(t);
        let points = &mut t.automation.lane_mut(self.target).points;
        // Starting midway through a song creates an anchor at the original
        // mixer value, so the first gesture immediately makes a ramp.
        if points.is_empty() && p.beat > 0. {
            points.push(Point {
                beat: 0.,
                value: initial,
            });
        }
        let i = points.partition_point(|k| k.beat < p.beat);
        if points.get(i).is_some_and(|k| k.beat == p.beat) {
            points[i] = p;
        } else if points.len() < MAX_LANE_POINTS {
            points.insert(i, p);
        } else {
            self.selection = None;
            return false;
        }
        self.select(t, p);
        true
    }

    fn move_point(&mut self, t: &mut Track, mut p: Point) {
        let Some(i) = self.selected(t) else { return };
        let points = &mut t.automation.lane_mut(self.target).points;
        if (i > 0 && points[i - 1].beat >= p.beat)
            || points.get(i + 1).is_some_and(|k| k.beat <= p.beat)
        {
            p.beat = points[i].beat;
        }
        points[i] = p;
        self.select(t, p);
    }

    fn remove(&mut self, t: &mut Track) {
        if let Some(i) = self.selected(t) {
            let points = &mut t.automation.lane_mut(self.target).points;
            points.remove(i);
            if points.is_empty() {
                t.automation.clear(self.target);
            }
        }
        self.selection = None;
    }
}

#[derive(Clone, Copy)]
struct Plot {
    area: Rect,
    ppb: f32,
    target: Target,
}

impl Plot {
    fn x(self, beat: f32) -> f32 {
        self.area.left() + beat * self.ppb
    }

    fn y(self, value: f32) -> f32 {
        self.area.bottom() - self.area.height() * self.target.normalize(value)
    }

    fn pos(self, p: Point) -> Pos2 {
        pos2(self.x(p.beat), self.y(p.value))
    }

    fn beat(self, x: f32, snap: f32, meter: &MeterMap) -> f32 {
        let max = (self.area.width() / self.ppb).min(MAX_BEATS);
        let beat = ((x - self.area.left()) / self.ppb).clamp(0., max);
        if snap == 0. {
            return beat;
        }
        crate::editor::snap_at(meter, 0., beat, snap).min(max)
    }

    fn point(self, pos: Pos2, snap: f32, meter: &MeterMap) -> Point {
        let mut value = self
            .target
            .value((self.area.bottom() - pos.y) / self.area.height());
        if snap != 0.
            && matches!(self.target, Target::Pan | Target::Volume)
            && (pos.y - self.y(0.)).abs() <= 2.
        {
            value = 0.;
        }
        Point {
            beat: self.beat(pos.x, snap, meter),
            value,
        }
    }

    fn nearest(self, t: &Track, pos: Pos2) -> Option<Point> {
        let points = &t.automation.lane(self.target)?.points;
        let from = points.partition_point(|k| self.x(k.beat) < pos.x - 9.);
        points[from..]
            .iter()
            .take_while(|k| self.x(k.beat) <= pos.x + 9.)
            .filter_map(|k| {
                let d = self.pos(*k).distance_sq(pos);
                (d <= 81.).then_some((d, *k))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, k)| k)
    }

    fn grid(self, p: &Painter, axis: &Painter, gutter: Rect, meter: &MeterMap) {
        let area = self.area;
        p.rect_filled(area.expand2(vec2(0., 7.)), 0., BASE);
        crate::editor::timeline_grid(
            p,
            meter,
            area.expand2(vec2(0., 6.)),
            self.ppb,
            area.top() - 17.,
        );
        let mut previous = f32::NEG_INFINITY;
        for &tick in self.target.ticks() {
            let y = self.y(tick);
            let strong = tick == 0. && matches!(self.target, Target::Volume | Target::Pan);
            line(
                p,
                pos2(area.left(), y),
                pos2(area.right(), y),
                if strong { BORDER } else { PANEL },
            );
            if gutter.width() > 0. && y - previous >= 13. {
                text(
                    axis,
                    pos2(gutter.right() - 4., y),
                    Align2::RIGHT_CENTER,
                    self.target.format(tick),
                    11.,
                    if strong { FG } else { DIM },
                );
                previous = y;
            }
        }
    }

    fn paint(
        self,
        ui: &Ui,
        t: &Track,
        selected: Option<usize>,
        hover: Option<Pos2>,
        accent: Color32,
    ) {
        let p = ui.painter();
        let area = self.area;
        let Some(lane) = t.automation.lane(self.target) else {
            let y = self.y(self.target.base(t));
            p.extend(Shape::dashed_line(
                &[
                    pos2(area.left().max(p.clip_rect().left()), y),
                    pos2(area.right().min(p.clip_rect().right()), y),
                ],
                Stroke::new(1.4_f32, accent),
                7.,
                5.,
            ));
            return;
        };
        let color = if lane.bypass { DIM } else { accent };
        let first = lane
            .points
            .partition_point(|k| self.x(k.beat) < p.clip_rect().left() - 8.);
        let last = lane
            .points
            .partition_point(|k| self.x(k.beat) <= p.clip_rect().right() + 8.);
        let mut path = Vec::with_capacity(last - first + 2);
        let from = first.saturating_sub(1);
        if from == 0 {
            path.push(pos2(area.left(), self.y(lane.points[0].value)));
        }
        path.extend(
            lane.points[from..(last + 1).min(lane.points.len())]
                .iter()
                .map(|k| self.pos(*k)),
        );
        if last == lane.points.len() {
            path.push(pos2(area.right(), path.last().unwrap().y));
        }
        let mut shade = Mesh::default();
        for &pos in &path {
            let i = shade.vertices.len() as u32;
            shade.colored_vertex(pos, color.gamma_multiply(0.24));
            shade.colored_vertex(pos2(pos.x, area.bottom()), color.gamma_multiply(0.02));
            if i > 0 {
                shade.add_triangle(i - 2, i - 1, i);
                shade.add_triangle(i, i - 1, i + 1);
            }
        }
        p.add(shade);
        p.add(Shape::line(path, Stroke::new(2_f32, color)));
        for i in first..last {
            let pos = self.pos(lane.points[i]);
            let lit = selected == Some(i) || hover.is_some_and(|h| h.distance_sq(pos) <= 81.);
            p.circle_filled(pos, if lit { 6. } else { 5. }, BASE);
            p.circle_filled(
                pos,
                if lit { 4.7 } else { 3.6 },
                if lit { FG } else { color },
            );
        }
    }
}

impl Studio {
    pub fn automation_example(&mut self) {
        self.select(0, Some(0));
        self.dock = Dock::Automation;
        let t = &mut self.project.tracks[0];
        self.lane.target = Target::Cutoff;
        for (beat, value) in [
            (0., 220.),
            (3., 540.),
            (7.5, 12_000.),
            (8., 16_000.),
            (12., 5_000.),
            (15.5, 300.),
            (16., 160.),
            (18., 1_200.),
            (22., 2_800.),
            (24., 14_000.),
            (30., 16_000.),
            (32., 400.),
        ] {
            self.lane.insert(t, Point { beat, value });
        }
        self.lane.selection = None;
    }

    pub fn delete_automation_point(&mut self) {
        if let Some(t) = self.project.tracks.get_mut(self.track) {
            self.lane.remove(t);
        }
    }

    pub fn open_automation(&mut self, index: usize, target: Target) {
        if self.track != index {
            self.select(index, Some(0));
        }
        self.dock = Dock::Automation;
        self.lane = LaneEditor {
            target,
            offset: self.lane.offset,
            ..Default::default()
        };
    }

    fn automation_controls(&mut self, ui: &mut Ui) {
        let accent = color(self.track);
        let capture_grid = self.capture_target("automation-grid");
        let proposed = self
            .producer
            .preview()
            .and_then(|p| p.tracks.get(self.track));
        let t = &mut self.project.tracks[self.track];
        if self.lane.selected(t).is_none() {
            self.lane.selection = None;
        }
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.spacing_mut().button_padding.x = 8.;
                for target in Target::ALL {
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
                            PINK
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
                    let snap = ui
                        .add(
                            InkButton::new(format!("1/{}", (4. / self.snap) as u32))
                                .min_size(vec2(63., 0.))
                                .dropdown(),
                        )
                        .on_hover_text("Grid spacing");
                    if capture_grid {
                        Popup::open_id(&snap.ctx, Popup::default_response_id(&snap));
                    }
                    Popup::menu(&snap).width(snap.rect.width()).show(|ui| {
                        for n in [4, 8, 16, 32] {
                            ui.ink_selectable_value(
                                &mut self.snap,
                                4. / n as f32,
                                format!("1/{n}"),
                            );
                        }
                    });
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

    fn automation_dial(&mut self, ui: &Ui, r: Rect) {
        let beat = self.cursor_beat().clamp(0., MAX_BEATS);
        let t = &mut self.project.tracks[self.track];
        let target = self.lane.target;
        let selected = self.lane.selected(t);
        let mut point = selected.map_or_else(
            || Point {
                beat,
                value: t
                    .automation
                    .read(target, beat)
                    .unwrap_or_else(|| target.base(t)),
            },
            |i| t.automation.lane(target).unwrap().points[i],
        );
        let hit = ui
            .interact(r, ui.id().with("point-dial"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeVertical)
            .on_hover_text(if selected.is_some() {
                "Adjust this point · Shift for precision · Double-click for mixer value"
            } else {
                "Turn to write a point at the playhead · Shift for precision"
            });
        let previous = target.normalize(point.value);
        let keys = if hit.has_focus() {
            ui.input(|i| i.key_pressed(Key::ArrowUp) as i8 - i.key_pressed(Key::ArrowDown) as i8)
        } else {
            0
        };
        if hit.double_clicked() || hit.dragged() || keys != 0 {
            point.value = if hit.double_clicked() {
                target.base(t)
            } else {
                let scale = if ui.input(|i| i.modifiers.shift) {
                    840.
                } else {
                    140.
                };
                let delta = hit.drag_delta();
                target.value(previous + (delta.x - delta.y + keys as f32 * 1.4) / scale)
            };
            if selected.is_some() {
                self.lane.move_point(t, point);
            } else if !self.lane.insert(t, point) {
                self.status = format!("This lane has reached the {MAX_LANE_POINTS} point limit");
            }
        }
        let norm = target.normalize(point.value);
        dial_sound(&hit, previous, norm);
        let p = ui.painter();
        let accent = color(self.track);
        let center = r.center();
        let radius = (r.height() * 0.5 - 23.).clamp(12., 29.);
        rotary(
            p,
            center,
            radius,
            norm,
            accent,
            hit.hovered() || hit.dragged(),
        );
        centered_text(
            p,
            center - vec2(0., radius + 13.),
            if selected.is_some() {
                "Point"
            } else {
                "At cursor"
            },
            bold(12.),
            DIM,
        );
        centered_text(
            p,
            center + vec2(0., radius + 12.),
            &target.format(point.value),
            bold(12.),
            accent,
        );
    }

    fn edit_envelope(&mut self, ui: &mut Ui, plot: Plot, hit: &Response) {
        let t = &mut self.project.tracks[self.track];
        let meter = &self.project.meter;
        let snap = if ui.input(|i| i.modifiers.shift) {
            0.
        } else {
            self.snap
        };
        let nearest = |pos| plot.nearest(t, pos);
        if hit.secondary_clicked() {
            if let Some(point) = hit.interact_pointer_pos().and_then(nearest) {
                self.lane.select(t, point);
                self.lane.remove(t);
            }
            return;
        }
        if (hit.clicked() || hit.drag_started_by(PointerButton::Primary))
            && let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .or(hit.interact_pointer_pos())
        {
            if let Some(point) = nearest(origin) {
                self.lane.select(t, point);
                self.lane.grab = plot.pos(point) - origin;
            } else {
                self.lane.grab = Vec2::ZERO;
                if !self.lane.insert(t, plot.point(origin, snap, meter)) {
                    self.status =
                        format!("This lane has reached the {MAX_LANE_POINTS} point limit");
                }
            }
        }
        if hit.dragged_by(PointerButton::Primary)
            && let Some(pointer) = hit.interact_pointer_pos()
        {
            self.lane
                .move_point(t, plot.point(pointer + self.lane.grab, snap, meter));
        }
        if hit.has_focus()
            && let Some(i) = self.lane.selected(t)
        {
            let (dx, dy) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowRight) as i8 - i.key_pressed(Key::ArrowLeft) as i8,
                    i.key_pressed(Key::ArrowUp) as i8 - i.key_pressed(Key::ArrowDown) as i8,
                )
            });
            if dx != 0 || dy != 0 {
                let mut k = t.automation.lane(plot.target).unwrap().points[i];
                let step = if snap == 0. { 1. / 128. } else { snap };
                k.beat = (k.beat + dx as f32 * step).clamp(0., MAX_BEATS);
                let scale = if snap == 0. { 0.001 } else { 0.01 };
                k.value = plot
                    .target
                    .value(plot.target.normalize(k.value) + dy as f32 * scale);
                self.lane.move_point(t, k);
            }
        }
    }

    pub fn automation_ui(&mut self, ui: &mut Ui) {
        if self.project.tracks.get(self.track).is_none() {
            ui.centered_and_justified(|ui| label(ui, "Add a track to draw automation."));
            return;
        }
        self.automation_controls(ui);
        let target = self.lane.target;
        let accent = color(self.track);
        let (row, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), (ui.available_height() - 24.).max(82.)),
            Sense::hover(),
        );
        // The dock and arrangement have 12pt and 10pt inner margins. Inset
        // the graph by eight more points for the handles on the end knots.
        let (left, ppb, total) = self.arrangement_scale(row.width() - 6.);
        let (gutter, chart) = row.split_left_right_at_x(row.left() + left - 10.);
        let axis = ui.painter().clone();
        let available = chart.width() - 16.;
        let width = total - left;
        let height = chart.height() - if width > available + 0.5 { 12. } else { 0. };
        if !self.panes.tracks_hidden {
            let dial = Rect::from_min_size(gutter.min, vec2(gutter.width() - 61., height));
            self.automation_dial(ui, dial);
            line(
                ui.painter(),
                dial.right_top() + vec2(0., 5.),
                dial.right_bottom() - vec2(0., 5.),
                RAISED,
            );
        }
        let mut readout = None;
        let mut proposed = false;
        ui.scope_builder(UiBuilder::new().max_rect(chart), |ui| {
            let scroll = ScrollArea::horizontal()
                .auto_shrink([false, false])
                .id_salt("automation-scroll")
                .horizontal_scroll_offset(self.lane.offset)
                .show(ui, |ui| {
                    let (full, _) =
                        ui.allocate_exact_size(vec2(width + 16., height), Sense::hover());
                    let area =
                        Rect::from_min_max(full.min + vec2(8., 26.), full.max - vec2(8., 8.));
                    let plot = Plot { area, ppb, target };
                    let ruler = ui
                        .interact(
                            Rect::from_min_max(full.min, pos2(full.right(), area.top() - 7.)),
                            ui.id().with("ruler"),
                            Sense::click_and_drag(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if let Some(pos) = ruler.interact_pointer_pos() {
                        let beat = plot.beat(pos.x, self.snap, self.transport_meter());
                        if ruler.clicked() {
                            self.seek(beat);
                        } else if ruler.dragged() || ruler.drag_stopped() {
                            self.scrubbing = Some(beat);
                        }
                    }
                    let hit = ui.interact(
                        area.expand(7.),
                        ui.id().with("envelope"),
                        Sense::click_and_drag(),
                    );
                    self.edit_envelope(ui, plot, &hit);
                    let hover = hit.hover_pos();
                    let t = &self.project.tracks[self.track];
                    let selected = self.lane.selected(t);
                    hit.on_hover_cursor(if hover.and_then(|p| plot.nearest(t, p)).is_some() {
                        CursorIcon::Grab
                    } else {
                        CursorIcon::Crosshair
                    });
                    plot.grid(ui.painter(), &axis, gutter, self.transport_meter());
                    if let Some(proposal) = self
                        .producer
                        .preview()
                        .and_then(|p| p.tracks.get(self.track))
                        && proposal.automation.lane(target) != t.automation.lane(target)
                    {
                        proposed = true;
                        plot.paint(ui, t, selected, hover, DIM);
                        plot.paint(ui, proposal, None, None, PINK);
                    } else {
                        plot.paint(ui, t, selected, hover, accent);
                    }
                    let x = plot.x(self.cursor_beat());
                    line(
                        ui.painter(),
                        pos2(x, area.top() - 6.),
                        pos2(x, area.bottom() + 6.),
                        AMBER,
                    );
                    readout = selected
                        .map(|i| t.automation.lane(target).unwrap().points[i])
                        .or_else(|| hover.map(|p| plot.point(p, self.snap, &self.project.meter)));
                });
            self.lane.offset = scroll.state.offset.x;
        });
        let (footer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 17.), Sense::hover());
        let t = &self.project.tracks[self.track];
        let point = readout.unwrap_or_else(|| Point {
            beat: self.cursor_beat(),
            value: t
                .automation
                .read(target, self.cursor_beat())
                .unwrap_or_else(|| target.base(t)),
        });
        let info = format!(
            "{}     {}",
            self.transport_meter().position(point.beat),
            target.format(point.value)
        );
        anchored_text(
            ui.painter(),
            footer.right_center() - vec2(7., 0.),
            Align::Max,
            &info,
            bold(12.),
            accent,
        );
        let hint = if proposed {
            "Producer proposal in pink   ·   Audition before keeping it"
        } else if t.automation.lane(target).is_some_and(|l| l.bypass) {
            "Bypassed   ·   The mixer controls this parameter"
        } else {
            "Click to add   ·   Drag to move   ·   Shift for free timing   ·   Right-click to erase"
        };
        text(
            ui.painter(),
            footer.left_center() + vec2(5., 0.),
            Align2::LEFT_CENTER,
            hint,
            12.,
            DIM,
        );
    }
}
