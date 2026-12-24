//! A track-level envelope editor. Horizontal positions and snapping share the
//! arrangement's quarter-note clock, including through changes of meter.
use crate::{editor::Snap, model::*, skin::*, studio::*, units};
use AutomationPoint as Point;
use AutomationTarget as Target;
use eframe::egui::*;

/// The track whose lanes the editor shows. The master takes the shape of one.
macro_rules! shown {
    ($s:ident) => {
        if $s.lane.master {
            &mut $s.master_lanes
        } else {
            &mut $s.project.tracks[$s.track]
        }
    };
}
mod controls;
mod lane_menu;
mod pencil;
impl Target {
    fn format(self, value: f32) -> String {
        match self {
            Self::Volume if value <= -60. => "Off".into(),
            Self::Volume => units::db(value),
            Self::Pan if value.abs() < 0.005 => "Center".into(),
            Self::Pan => format!(
                "{} {:.0}",
                if value < 0. { "L" } else { "R" },
                value.abs() * 100.
            ),
            Self::CompThreshold | Self::EqGain(_) => units::db(value),
            Self::ReverbDecay => format!("{value:.2} s"),
            Self::HighPass | Self::Cutoff if value >= 1000. => format!("{:.1} kHz", value / 1000.),
            Self::HighPass | Self::Cutoff => format!("{value:.0} Hz"),
            _ => units::percent(value),
        }
    }

    fn ticks(self) -> &'static [f32] {
        match self {
            Self::Volume => &[12., 0., -12., -24., -36., -48., -60.],
            Self::Pan => &[1., 0.5, 0., -0.5, -1.],
            Self::EqGain(_) => &[24., 12., 0., -12., -24.],
            Self::CompThreshold => &[0., -20., -40., -60., -80.],
            Self::Width => &[2., 1.5, 1., 0.5, 0.],
            Self::ReverbDecay => &[20., 5., 1., 0.5, 0.1],
            Self::EchoFeedback => &[0.95, 0.75, 0.5, 0.25, 0.],
            Self::HighPass => &[20_000., 5000., 1000., 200., 20.],
            Self::Cutoff => &[20_000., 5000., 1000., 200., 40.],
            _ => &[1., 0.75, 0.5, 0.25, 0.],
        }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct LaneEditor {
    pub(crate) target: Target,
    /// The lanes are the master's, not the selected track's.
    #[serde(default)]
    pub(crate) master: bool,
    #[serde(skip)]
    selection: Option<(u64, Target, Point)>,
    /// Every picked point, or empty when there is just one.
    #[serde(skip)]
    group: Vec<Point>,
    #[serde(skip)]
    grab: Vec2,
    /// Drag to draw instead of moving points.
    #[serde(default)]
    pub(crate) pencil: bool,
    #[serde(skip)]
    stroke: Option<std::sync::Arc<pencil::Stroke>>,
    pub(crate) offset: f32,
    /// Where the arrangement should scroll vertically next.
    #[serde(skip)]
    pub(crate) reveal: Option<f32>,
}

impl LaneEditor {
    #[cfg(test)]
    pub(crate) fn target(&self) -> Target {
        self.target
    }
    fn select(&mut self, t: &Track, point: Point) {
        self.selection = Some((t.channel_id(), self.target, point));
        self.group.clear();
    }

    /// The picked points of this lane, in order.
    fn members(&self, t: &Track) -> Vec<usize> {
        let Some(i) = self.selected(t) else {
            return vec![];
        };
        let points = &t.automation.lane(self.target).unwrap().points;
        let mut all: Vec<_> = (self.group.iter())
            .filter_map(|p| {
                let k = points.partition_point(|q| q.beat < p.beat);
                (points.get(k) == Some(p)).then_some(k)
            })
            .collect();
        if !all.contains(&i) {
            return vec![i];
        }
        all.sort_unstable();
        all
    }

    fn set_members(&mut self, t: &Track, all: &[usize], first: usize) {
        let Some(lane) = t.automation.lane(self.target) else {
            return;
        };
        self.select(t, lane.points[first]);
        if all.len() > 1 {
            self.group = all.iter().map(|&k| lane.points[k]).collect();
        }
    }

    pub(crate) fn select_all(&mut self, t: &Track) {
        let count = t.automation.lane(self.target).map_or(0, |l| l.points.len());
        if count > 0 {
            let first = self.selected(t).unwrap_or(0);
            self.set_members(t, &(0..count).collect::<Vec<_>>(), first);
        }
    }

    /// Ctrl-click adds a point to the picked ones or takes it out.
    fn toggle(&mut self, t: &Track, point: Point) {
        let points = &t.automation.lane(self.target).unwrap().points;
        let at = points.partition_point(|k| k.beat < point.beat);
        let mut all = self.members(t);
        match all.iter().position(|&k| k == at) {
            Some(n) => {
                all.remove(n);
            }
            None => all.push(at),
        }
        match all.last().copied() {
            Some(first) => self.set_members(t, &all, first),
            None => {
                self.selection = None;
                self.group.clear();
            }
        }
    }

    /// Moves every picked point as far as the given one went.
    fn move_group(&mut self, t: &mut Track, to: Point) {
        let all = self.members(t);
        let Some(i) = self.selected(t).filter(|_| all.len() > 1) else {
            self.move_point(t, to);
            return;
        };
        let target = self.target;
        let points = &mut t.automation.lane_mut(target).points;
        let mut dt = to.beat - points[i].beat;
        let dv = target.normalize(to.value) - target.normalize(points[i].value);
        // Points never pass the ones that stay behind.
        let clear = |k: usize| {
            let beat = points[k].beat + dt;
            let before = k.checked_sub(1).filter(|n| !all.contains(n));
            let after = Some(k + 1).filter(|n| *n < points.len() && !all.contains(n));
            (0.0..=MAX_BEATS).contains(&beat)
                && before.is_none_or(|n| points[n].beat < beat)
                && after.is_none_or(|n| points[n].beat > beat)
        };
        if !all.iter().all(|&k| clear(k)) {
            dt = 0.;
        }
        for &k in &all {
            let p = &mut points[k];
            p.beat += dt;
            if dv != 0. {
                p.value = target.value((target.normalize(p.value) + dv).clamp(0., 1.));
            }
        }
        self.set_members(t, &all, i);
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
                ..Default::default()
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
        let all = self.members(t);
        if !all.is_empty() {
            let points = &mut t.automation.lane_mut(self.target).points;
            for i in all.into_iter().rev() {
                points.remove(i);
            }
            if points.is_empty() {
                t.automation.clear(self.target);
            }
        }
        self.selection = None;
        self.group.clear();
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

    fn beat(self, x: f32, snap: Snap, meter: &MeterMap) -> f32 {
        let max = (self.area.width() / self.ppb).min(MAX_BEATS);
        let beat = ((x - self.area.left()) / self.ppb).clamp(0., max);
        snap.snap(meter, 0., beat).min(max)
    }

    fn point(self, pos: Pos2, snap: Snap, meter: &MeterMap) -> Point {
        let mut value = self
            .target
            .value((self.area.bottom() - pos.y) / self.area.height());
        if snap != Snap::OFF
            && matches!(self.target, Target::Pan | Target::Volume)
            && (pos.y - self.y(0.)).abs() <= 2.
        {
            value = 0.;
        }
        Point {
            beat: self.beat(pos.x, snap, meter),
            value,
            ..Default::default()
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

    fn paint(self, ui: &Ui, t: &Track, selected: &[usize], hover: Option<Pos2>, accent: Color32) {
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
        let (first, last) = self.visible(lane, p.clip_rect());
        let path = self.path(lane, p.clip_rect());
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
            let lit = selected.contains(&i) || hover.is_some_and(|h| h.distance_sq(pos) <= 81.);
            p.circle_filled(pos, if lit { 6. } else { 5. }, BASE);
            p.circle_filled(
                pos,
                if lit { 4.7 } else { 3.6 },
                if lit { FG } else { color },
            );
        }
    }

    /// The points in view, as a range.
    fn visible(self, lane: &AutomationLane, view: Rect) -> (usize, usize) {
        let points = &lane.points;
        (
            points.partition_point(|k| self.x(k.beat) < view.left() - 8.),
            points.partition_point(|k| self.x(k.beat) <= view.right() + 8.),
        )
    }

    /// The curve in view.
    fn path(self, lane: &AutomationLane, view: Rect) -> Vec<Pos2> {
        let area = self.area;
        let (first, last) = self.visible(lane, view);
        let mut path = Vec::with_capacity(last - first + 2);
        let from = first.saturating_sub(1);
        if from == 0 {
            path.push(pos2(area.left(), self.y(lane.points[0].value)));
        }
        let visible = &lane.points[from..(last + 1).min(lane.points.len())];
        path.push(self.pos(visible[0]));
        for pair in visible.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let end = self.pos(b);
            if a.curve == Curve::Hold {
                path.push(pos2(end.x, self.y(a.value)));
            } else if a.curve != Curve::Linear {
                let start = self.pos(a);
                let left = start.x.max(view.left() - 1.);
                let right = end.x.min(view.right() + 1.);
                for n in 0..=(right - left).max(0.).ceil() as usize {
                    let x = (left + n as f32).min(right);
                    let beat = remap_clamp(x, start.x..=end.x, a.beat..=b.beat);
                    path.push(pos2(x, self.y(lane.at(beat))));
                }
            }
            path.push(end);
        }
        if last == lane.points.len() {
            path.push(pos2(area.right(), path.last().unwrap().y));
        }
        path
    }

    /// The track's other lanes, faintly, and where each one leaves the view.
    fn others(self, p: &Painter, t: &Track) -> Vec<(f32, Target)> {
        let view = p.clip_rect();
        let mut names = vec![];
        for lane in t.automation.active().filter(|l| l.target != self.target) {
            let plot = Plot {
                target: lane.target,
                ..self
            };
            let path = plot.path(lane, view);
            let y = path.last().map_or(0., |p| p.y);
            p.add(Shape::line(
                path,
                Stroke::new(1.2_f32, DIM.gamma_multiply(0.7)),
            ));
            names.push((y, lane.target));
        }
        names
    }

    /// Names the other lanes without overlapping. Returns the one clicked.
    fn names(self, ui: &Ui, mut names: Vec<(f32, Target)>) -> Option<Target> {
        let p = ui.painter();
        let view = p.clip_rect();
        let mut picked = None;
        names.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut top = self.area.top();
        let right = view.right().min(self.area.right()) - 6.;
        for (y, target) in names {
            let name = p.layout_no_wrap(target.label().into(), bold(11.5), DIM);
            let size = name.size() + vec2(10., 4.);
            let y = (y - size.y - 2.).max(top);
            if y + size.y > self.area.bottom() {
                break;
            }
            top = y + size.y + 1.;
            let r = Rect::from_min_size(pos2(right - size.x, y), size);
            let hit = ui
                .interact(r, ui.id().with(("other lane", target)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let ink = if hit.hovered() { FG } else { DIM };
            p.rect_filled(r, 4., if hit.hovered() { RAISED } else { BASE });
            p.galley_with_override_text_color(r.min + vec2(5., 2.), name, ink);
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, target.label()));
            if hit.on_hover_text("Edit this lane").clicked() {
                picked = Some(target);
            }
        }
        picked
    }
}

impl Studio {
    /// Draws the lane that is being edited over the clips of a track.
    pub(crate) fn lane_over_clips(&self, p: &Painter, i: usize, area: Rect, ppb: f32) {
        if self.dock != Dock::Automation || self.panes.collapsed || self.lane.master {
            return;
        }
        let target = self.lane.target;
        let lane = self.project.tracks[i].automation.lane(target);
        let Some(lane) = lane.filter(|l| !l.bypass && !l.points.is_empty()) else {
            return;
        };
        let path = Plot { area, ppb, target }.path(lane, p.clip_rect());
        p.add(Shape::line(path.clone(), Stroke::new(3.6_f32, BASE)));
        let ink = if i == self.track { FG } else { DIM };
        p.add(Shape::line(path, Stroke::new(1.6_f32, ink)));
    }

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
            self.lane.insert(
                t,
                Point {
                    beat,
                    value,
                    ..Default::default()
                },
            );
        }
        self.lane.selection = None;
    }

    pub fn delete_automation_point(&mut self) {
        if self.lane.master {
            self.master_lanes = self.project.master_track();
            self.lane.remove(&mut self.master_lanes);
            self.project.master_automation = self.master_lanes.automation.clone();
        } else if let Some(t) = self.project.tracks.get_mut(self.track) {
            self.lane.remove(t);
        }
    }

    /// Arrows move the picked points, or with `walk` pick the next one.
    pub(crate) fn nudge_automation(&mut self, x: i16, y: i16, walk: bool, fine: bool) -> bool {
        let mut t = if self.lane.master {
            self.project.master_track()
        } else if let Some(t) = self.project.tracks.get(self.track) {
            t.clone()
        } else {
            return false;
        };
        let target = self.lane.target;
        let Some(points) = t.automation.lane(target).map(|l| l.points.clone()) else {
            return false;
        };
        let picked = self.lane.selected(&t);
        if walk || picked.is_none() {
            if x == 0 || points.is_empty() {
                return picked.is_some();
            }
            let beat = self.cursor_beat();
            let next = match picked {
                Some(i) => {
                    (i as isize + isize::from(x)).clamp(0, points.len() as isize - 1) as usize
                }
                None => points
                    .partition_point(|p| p.beat < beat)
                    .min(points.len() - 1),
            };
            self.lane.select(&t, points[next]);
            return true;
        }
        let mut to = points[picked.unwrap()];
        to.beat = (to.beat + f32::from(x) * self.snap.nudge(&self.project.meter, to.beat))
            .clamp(0., MAX_BEATS);
        if y != 0 {
            let step = if fine { 0.002 } else { 0.02 };
            let level = target.normalize(to.value) + f32::from(y) * step;
            to.value = target.value(level.clamp(0., 1.));
        }
        self.lane.move_group(&mut t, to);
        if self.lane.master {
            self.project.master_automation = t.automation.clone();
            self.master_lanes = t;
        } else {
            self.project.tracks[self.track] = t;
        }
        true
    }

    pub fn select_automation(&mut self) {
        if self.lane.master {
            self.lane.select_all(&self.project.master_track());
        } else if let Some(t) = self.project.tracks.get(self.track) {
            self.lane.select_all(t);
        }
    }

    fn lanes_shown(&self) -> &Track {
        if self.lane.master {
            &self.master_lanes
        } else {
            &self.project.tracks[self.track]
        }
    }
    /// The color of what the editor shows.
    fn lane_color(&self) -> Color32 {
        if self.lane.master {
            AMBER
        } else {
            tint(self.project.tracks[self.track].tint, color(self.track))
        }
    }

    /// Show a track's lane, or the master's volume.
    pub fn open_automation(&mut self, index: usize, target: Target) {
        let master = index == MASTER;
        if !master && self.track != index {
            self.select(index, Some(0));
        }
        self.dock = Dock::Automation;
        self.lane = LaneEditor {
            target,
            master,
            offset: self.lane.offset,
            pencil: self.lane.pencil,
            ..Default::default()
        };
    }

    fn automation_dial(&mut self, ui: &Ui, r: Rect) {
        let beat = self.cursor_beat().clamp(0., MAX_BEATS);
        let t = shown!(self);
        let target = self.lane.target;
        let selected = self.lane.selected(t);
        let mut point = selected.map_or_else(
            || Point {
                beat,
                value: t
                    .automation
                    .read(target, beat)
                    .unwrap_or_else(|| target.base(t)),
                ..Default::default()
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
        let accent = self.lane_color();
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
        let t = shown!(self);
        let meter = &self.project.meter;
        let snap = self.snap.unless_shift(ui.ctx());
        self.lane.menu(hit, plot, t, snap, meter);
        if self.lane.pencil && self.lane.draw(ui, plot, t, hit) {
            return;
        }
        let nearest = |pos| plot.nearest(t, pos);
        let add = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let band = hit.id.with("point band");
        if add
            && hit.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && nearest(origin).is_none()
        {
            ui.data_mut(|d| d.insert_temp(band, true));
        }
        if ui.data(|d| d.get_temp(band)).unwrap_or(false) {
            if let Some(rect) = crate::editor::selection::marquee(hit, ui.painter())
                && let Some(lane) = t.automation.lane(plot.target)
            {
                let all: Vec<_> = (0..lane.points.len())
                    .filter(|&k| rect.contains(plot.pos(lane.points[k])))
                    .collect();
                if let Some(&first) = all.first() {
                    self.lane.set_members(t, &all, first);
                }
            } else {
                ui.data_mut(|d| d.insert_temp(band, false));
            }
            return;
        }
        if add && hit.clicked() {
            if let Some(point) = hit.interact_pointer_pos().and_then(nearest) {
                self.lane.toggle(t, point);
            }
            return;
        }
        if (hit.clicked() || hit.drag_started_by(PointerButton::Primary))
            && let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .or(hit.interact_pointer_pos())
        {
            if let Some(point) = nearest(origin) {
                let held = !hit.clicked() && {
                    let points = &t.automation.lane(plot.target).unwrap().points;
                    let all = self.lane.members(t);
                    let at = all.iter().copied().find(|&k| points[k] == point);
                    if let Some(at) = at {
                        self.lane.set_members(t, &all, at);
                    }
                    at.is_some()
                };
                if !held {
                    self.lane.select(t, point);
                }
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
            let mut next = plot.point(pointer + self.lane.grab, snap, meter);
            if let Some(i) = self.lane.selected(t) {
                next.curve = t.automation.lane(self.lane.target).unwrap().points[i].curve;
            }
            self.lane.move_group(t, next);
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
                let step = snap.nudge(meter, k.beat);
                k.beat = (k.beat + dx as f32 * step).clamp(0., MAX_BEATS);
                let scale = if snap == Snap::OFF { 0.001 } else { 0.01 };
                k.value = plot
                    .target
                    .value(plot.target.normalize(k.value) + dy as f32 * scale);
                self.lane.move_group(t, k);
            }
        }
    }

    pub fn automation_ui(&mut self, ui: &mut Ui) {
        if self.lane.master {
            // Every other control is a track's own.
            self.lane.target = Target::Volume;
        } else if self.project.tracks.get(self.track).is_none() {
            ui.centered_and_justified(|ui| label(ui, "Add a track to draw automation."));
            return;
        }
        self.automation_controls(ui);
        let target = self.lane.target;
        let accent = self.lane_color();
        let (row, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), ui.available_height().max(82.)),
            Sense::hover(),
        );
        // The dock and arrangement have 12pt and 10pt inner margins. Inset
        // the graph by eight more points for the handles on the end knots.
        let span = row.width() - 6.;
        let left = self.panes.headers(span);
        let chart = row.with_min_x(row.left() + left - 2.);
        if let Some(wheel) = crate::editor::zoom::wheel(ui, chart)
            && wheel.x != 1.
        {
            self.zoom_timeline(span, self.zoom * wheel.x, Some(wheel.at.x));
        }
        let (left, ppb, total) = self.arrangement_scale(span);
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
        let mut other = None;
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
                    let t = self.lanes_shown();
                    let selected = self.lane.selected(t);
                    let grab =
                        !self.lane.pencil && hover.and_then(|p| plot.nearest(t, p)).is_some();
                    hit.on_hover_cursor(if grab {
                        CursorIcon::Grab
                    } else {
                        CursorIcon::Crosshair
                    });
                    plot.grid(ui.painter(), &axis, gutter, self.transport_meter());
                    let names = plot.others(ui.painter(), t);
                    plot.paint(ui, t, &self.lane.members(t), hover, accent);
                    other = plot.names(ui, names);
                    light(
                        ui.painter(),
                        area,
                        4.,
                        self.glow.level(Mark::Lane(t.id.0, target)),
                    );
                    let x = plot.x(self.cursor_beat());
                    line(
                        ui.painter(),
                        pos2(x, area.top() - 6.),
                        pos2(x, area.bottom() + 6.),
                        PLAYHEAD,
                    );
                    readout = selected
                        .map(|i| t.automation.lane(target).unwrap().points[i])
                        .or_else(|| hover.map(|p| plot.point(p, self.snap, &self.project.meter)))
                        .map(|point| (point, plot.pos(point)));
                });
            self.lane.offset = scroll.state.offset.x;
        });
        if let Some(target) = other {
            self.lane.target = target;
            self.lane.selection = None;
        }
        let t = self.lanes_shown();
        let p = ui.painter();
        // The dial reads the cursor. A tag beside the point reads that point.
        if let Some((point, at)) = readout {
            let info = format!(
                "{}     {}",
                self.transport_meter().place(point.beat),
                target.format(point.value)
            );
            let g = p.layout_no_wrap(info, digits(12.), FG);
            let size = g.size() + vec2(14., 6.);
            let above = at.y - size.y - 12.;
            let top = if above > chart.top() + 26. {
                above
            } else {
                at.y + 14.
            };
            let left = (at.x - size.x / 2.).clamp(chart.left(), chart.right() - size.x - 8.);
            let tag = Rect::from_min_size(pos2(left, top), size);
            p.rect(
                tag,
                4.,
                PANEL,
                Stroke::new(1_f32, BORDER),
                StrokeKind::Inside,
            );
            p.galley(tag.min + vec2(7., 3.), g, FG);
        }
        let lane = t.automation.lane(target);
        let hint = if lane.is_some_and(|l| l.bypass) {
            "Bypassed · The mixer controls this parameter"
        } else if lane.is_some_and(|l| !l.points.is_empty()) {
            ""
        } else if self.lane.pencil {
            "Drag to draw · Click to add a point · Right-click for options"
        } else {
            "Click to add a point · Right-click for options"
        };
        let bottom = chart.center_bottom() - vec2(0., 26.);
        centered_text(p, bottom, hint, FontId::proportional(12.5), DIM);
        if self.lane.master {
            let lanes = &self.master_lanes.automation;
            if self.project.master_automation != *lanes {
                self.project.master_automation = lanes.clone();
            }
        }
    }
}

#[test]
fn picked_points_move_and_go_together() {
    let mut t = Track::new("Keys", Sound::Keys);
    let mut lane = LaneEditor::default();
    let point = |beat, value| Point {
        beat,
        value,
        ..Default::default()
    };
    for beat in 0..4 {
        lane.insert(&mut t, point(beat as f32, -20.));
    }
    lane.select(&t, point(1., -20.));
    lane.toggle(&t, point(2., -20.));
    assert_eq!(lane.members(&t), [1, 2]);
    lane.move_group(&mut t, point(2.5, -20.));
    let beats = |t: &Track, l: &LaneEditor| -> Vec<f32> {
        let points = &t.automation.lane(l.target).unwrap().points;
        points.iter().map(|p| p.beat).collect()
    };
    assert_eq!(beats(&t, &lane), [0., 1.5, 2.5, 3.]);
    // The last point stays, so the group cannot pass it.
    lane.move_group(&mut t, point(4., -20.));
    assert_eq!(beats(&t, &lane), [0., 1.5, 2.5, 3.]);
    lane.toggle(&t, point(1.5, -20.));
    assert_eq!(lane.members(&t), [2]);
    lane.select_all(&t);
    lane.toggle(&t, point(0., -20.));
    lane.remove(&mut t);
    assert_eq!(beats(&t, &lane), [0.]);
}
