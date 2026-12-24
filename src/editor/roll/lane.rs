use super::*;
use crate::model::Control;
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Draw,
    Line,
    Steps,
    Move,
    Erase,
}
#[derive(Clone)]
pub(super) struct Lane {
    pub open: bool,
    pub height: f32,
    control: Option<Control>,
    cc: u8,
    mode: Mode,
    glide: bool,
    anchor: Option<(f32, f32)>,
    moving: Option<usize>,
}
fn canonical(cc: u8) -> Control {
    match cc {
        1 => Control::Modulation,
        11 => Control::Expression,
        64 => Control::Sustain,
        _ => Control::Cc(cc),
    }
}
impl Lane {
    pub fn load(ui: &Ui) -> Self {
        ui.data(|d| d.get_temp(Id::new("expression lane")))
            .unwrap_or_else(|| {
                let demo = ui.data(|d| {
                    d.get_temp::<bool>(Id::new("demo modulation"))
                        .unwrap_or_default()
                });
                Self {
                    open: (ui.available_height() >= 245. || demo)
                        && !ui.data(|d| {
                            d.get_temp::<bool>(Id::new("demo chord"))
                                .unwrap_or_default()
                        }),
                    height: 66.,
                    control: demo.then_some(Control::Modulation),
                    cc: 74,
                    mode: Mode::Draw,
                    glide: true,
                    anchor: None,
                    moving: None,
                }
            })
    }
    pub fn save(self, ui: &Ui) {
        ui.data_mut(|d| d.insert_temp(Id::new("expression lane"), self));
    }
    pub fn header(&mut self, ui: &mut Ui) {
        let name = match self.control {
            None => "Velocity".into(),
            Some(Control::PitchBend) => "Pitch bend".into(),
            Some(Control::Cc(k)) => format!("CC {k}"),
            Some(c) => format!("{c:?}"),
        };
        let hit = ui.add(InkButton::new(name).dropdown());
        Popup::menu(&hit)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                for (c, name) in [
                    (None, "Velocity"),
                    (Some(Control::PitchBend), "Pitch bend"),
                    (Some(Control::Modulation), "Modulation"),
                    (Some(Control::Expression), "Expression"),
                    (Some(Control::Sustain), "Sustain"),
                    (Some(Control::Pressure), "Pressure"),
                ] {
                    if ui
                        .ink_selectable_value(&mut self.control, c, name)
                        .clicked()
                    {
                        ui.close();
                    }
                }
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(&mut self.cc).range(0..=127).prefix("CC "));
                    if ui.ink_button("Choose").clicked() {
                        self.control = Some(canonical(self.cc));
                        ui.close();
                    }
                });
            });
        let mut modes = vec![
            (Mode::Draw, "Draw"),
            (Mode::Line, "Line"),
            (Mode::Steps, "Steps"),
            (Mode::Move, "Move"),
            (Mode::Erase, "Erase"),
        ];
        modes.retain(|&(m, _)| self.control.is_some() || m != Mode::Move);
        segments(ui, &mut self.mode, &modes);
        if self.control.is_some() {
            tick(ui, &mut self.glide, "Glide");
        } else if self.mode == Mode::Move {
            self.mode = Mode::Draw;
        }
    }
    pub fn draw(&mut self, ui: &mut Ui, s: &mut Studio, x: f32, ppb: f32, key: f32, height: f32) {
        let (outer, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), (height - 5.).max(10.)),
            Sense::hover(),
        );
        let grip = ui
            .interact(
                Rect::from_min_size(outer.min, vec2(outer.width(), 6.)),
                ui.id().with("resize"),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeVertical);
        if grip.dragged() {
            self.height = (self.height - grip.drag_delta().y).clamp(46., 320.);
        }
        let r = Rect::from_min_max(outer.min + vec2(key, 9.), outer.max - vec2(10., 4.));
        if !r.is_positive() {
            return;
        }
        let h = ui
            .interact(r, ui.id().with("lane"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Crosshair);
        let range = self.control.map_or(0.0..=1., Control::range);
        let (lo, hi) = (*range.start(), *range.end());
        let point =
            |b: f32, v: f32| pos2(x + b * ppb, r.bottom() - (v - lo) / (hi - lo) * r.height());
        let p = ui.painter();
        line(
            p,
            outer.left_top(),
            outer.right_top(),
            if grip.hovered() { FG } else { BORDER },
        );
        for v in [lo, hi] {
            text(
                p,
                pos2(r.left() - 8., point(0., v).y),
                Align2::RIGHT_CENTER,
                match self.control {
                    None => units::velocity(v),
                    _ => units::minus(format!("{v}")),
                },
                10.,
                DIM,
            );
        }
        let p = p.with_clip_rect(r.expand(3.).intersect(ui.clip_rect()));
        p.rect_filled(r, 0., BASE);
        let preview = tools_ui::preview(ui.ctx());
        let c = preview
            .as_ref()
            .and_then(|p| p.tracks.get(s.track)?.clips.get(s.clip?))
            .unwrap_or_else(|| s.selected().unwrap());
        let snap = s.snap;
        let max = c.length.next_down();
        let (start, meter) = (c.start, s.transport_meter());
        let seen = start + ((r.left() - x) / ppb).max(0.)..start + ((r.right() - x) / ppb).min(max);
        for q in snap.lines(meter, start, seen, ppb) {
            let px = x + (q - start) * ppb;
            line(&p, pos2(px, r.top()), pos2(px, r.bottom()), RAISED);
        }
        line(&p, r.left_center(), r.right_center(), BORDER);
        let at = |pos: Pos2| {
            (
                ((pos.x - x) / ppb).clamp(0., max),
                (lo + (hi - lo) * (r.bottom() - pos.y) / r.height()).clamp(lo, hi),
            )
        };
        let pos = h.interact_pointer_pos().or_else(|| h.hover_pos());
        let mut nearest = None;
        let mut distance = 9.;
        let mut consider = |i, q: Pos2| {
            if let Some(pos) = pos
                && pos.distance(q) < distance
            {
                distance = pos.distance(q);
                nearest = Some(i);
            }
        };
        let own = tint(s.project.tracks[s.track].tint, color(s.track));
        let accent = track_ink(tint(c.tint, own));
        if let Some(k) = self.control {
            let mut prev = point(0., if k == Control::Expression { 1. } else { 0. });
            let mut glide = false;
            let mut points: Vec<_> = c
                .controls
                .iter()
                .enumerate()
                .filter(|(_, q)| q.control == k)
                .collect();
            points.sort_by(|a, b| a.1.beat.total_cmp(&b.1.beat));
            points.dedup_by(|a, b| a.1.beat == b.1.beat);
            for (i, q) in points {
                let next = point(q.beat, q.value);
                if !glide {
                    let corner = pos2(next.x, prev.y);
                    line(&p, prev, corner, accent);
                    prev = corner;
                }
                line(&p, prev, next, accent);
                p.circle_filled(next, 3., FG);
                consider(i, next);
                prev = next;
                glide = q.glide;
            }
            line(&p, prev, pos2(point(max, 0.).x, prev.y), accent);
        } else {
            let index = expression::Index::get(ui, c);
            for i in index.visible((r.left() - x - 3.) / ppb, (r.right() - x + 3.) / ppb, 0.) {
                let n = &c.notes[i];
                let q = point(n.start, n.velocity);
                if q.x < r.left() - 3. || q.x > r.right() + 3. {
                    continue;
                }
                p.line_segment(
                    [q, pos2(q.x, r.bottom())],
                    Stroke::new(
                        2_f32,
                        if s.notes_selected.contains(&i) {
                            FG
                        } else {
                            accent
                        },
                    ),
                );
                p.circle_filled(q, 2.5, FG);
                consider(i, q);
            }
        }
        let target = h.id.with("value");
        if h.secondary_clicked() {
            ui.data_mut(|d| d.insert_temp(target, nearest));
        }
        crate::skin::context_menu(&h, |ui| {
            let Some(i) = ui.data(|d| d.get_temp::<Option<usize>>(target)).flatten() else {
                ui.label("Right-click a point");
                return;
            };
            let c = s.selected_mut().unwrap();
            if let Some(k) = self.control {
                if let Some(q) = c.controls.get_mut(i).filter(|q| q.control == k) {
                    ui.add(
                        DragValue::new(&mut q.value)
                            .range(range.clone())
                            .speed(0.01)
                            .prefix("Value "),
                    );
                    tick(ui, &mut q.glide, "Glide to next");
                    if ui.ink_button("Delete point").clicked() {
                        c.controls.remove(i);
                        ui.close();
                    }
                }
            } else if let Some(n) = c.notes.get_mut(i) {
                ui.add(
                    DragValue::new(&mut n.velocity)
                        .range(0.0..=1.)
                        .speed(1. / 127.)
                        .custom_formatter(|v, _| units::velocity(v as f32))
                        .custom_parser(units::read_velocity)
                        .prefix("Velocity "),
                );
            }
        });
        let Some(pos) = pos else { return };
        if !(h.clicked()
            || h.dragged_by(PointerButton::Primary)
            || h.drag_stopped_by(PointerButton::Primary))
        {
            return;
        }
        let (mut b, v) = at(pos);
        if h.drag_started() || h.clicked() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            self.anchor = Some(at(origin));
            self.moving = if let Some(k) = self.control {
                s.selected()
                    .unwrap()
                    .controls
                    .iter()
                    .enumerate()
                    .find(|(_, q)| q.control == k && point(q.beat, q.value).distance(origin) < 9.)
                    .map(|x| x.0)
            } else {
                None
            };
        }
        let (mut a, u) = self.anchor.unwrap_or((b, v));
        let meter = s.transport_meter().clone();
        let c = s.selected_mut().unwrap();
        let start = c.start;
        let cell = |beat: f32| {
            let (a, b) = snap.stepped().cell(&meter, start, start + beat);
            (a - start, b - start)
        };
        if self.mode == Mode::Move {
            if let Some(i) = self.moving
                && let Some(q) = c
                    .controls
                    .get_mut(i)
                    .filter(|q| Some(q.control) == self.control)
            {
                q.beat = b;
                q.value = v;
            }
            if h.drag_stopped() {
                c.controls.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            }
            return;
        }
        if matches!(self.mode, Mode::Line | Mode::Erase) && h.dragged() {
            p.line_segment([point(a, u), point(b, v)], Stroke::new(2_f32, FG));
            return;
        }
        if self.mode == Mode::Erase
            && h.clicked()
            && let Some(i) = nearest
            && self.control.is_some()
        {
            c.controls.remove(i);
            return;
        }
        if self.mode == Mode::Steps {
            a = cell(a).0;
            b = cell(b).0;
        }
        let (l, r) = (a.min(b), a.max(b));
        if let Some(control) = self.control {
            stroke(c, control, self.mode, self.glide, (a, u), (b, v));
        } else {
            let pad = 4. / ppb;
            for n in &mut c.notes {
                if n.start >= l - pad
                    && if self.mode == Mode::Steps {
                        n.start < cell(r).1
                    } else {
                        n.start <= r + pad
                    }
                {
                    n.velocity = if self.mode == Mode::Erase {
                        0.
                    } else if self.mode == Mode::Steps || a == b {
                        v
                    } else {
                        u + (v - u) * ((n.start - a) / (b - a)).clamp(0., 1.)
                    };
                }
            }
        }
        self.anchor = Some((b, v));
    }
}

fn stroke(
    c: &mut Clip,
    control: Control,
    mode: Mode,
    glide: bool,
    from: (f32, f32),
    to: (f32, f32),
) {
    let ((a, u), (b, v)) = if from.0 < to.0 {
        (from, to)
    } else {
        (to, from)
    };
    c.controls
        .retain(|q| q.control != control || q.beat < a || q.beat > b);
    if mode == Mode::Erase {
        return;
    }
    let interpolate = mode == Mode::Line || (glide && mode != Mode::Steps);
    if a < b {
        c.controls.push(ControlPoint {
            control,
            beat: a,
            value: u,
            glide: interpolate,
        });
    }
    c.controls.push(ControlPoint {
        control,
        beat: b,
        value: if a == b { to.1 } else { v },
        glide: glide && mode != Mode::Steps,
    });
    c.controls.sort_by(|a, b| a.beat.total_cmp(&b.beat));
}

#[test]
fn backwards_lines_steps_and_range_delete_preserve_other_controllers() {
    let mut c = Clip::new("Phrase", 0., 4.);
    let k = Control::Pressure;
    stroke(
        &mut c,
        Control::Modulation,
        Mode::Draw,
        true,
        (1., 0.),
        (1., 0.3),
    );
    stroke(&mut c, k, Mode::Line, false, (2., 1.), (0., 0.2));
    assert!(c.controls[0].glide);
    assert_eq!(c.controls[0].value, 0.2);
    assert!(!c.controls[2].glide);
    stroke(&mut c, k, Mode::Steps, true, (0., 0.4), (2., 0.7));
    assert!(!c.controls[0].glide);
    stroke(&mut c, k, Mode::Erase, false, (0., 0.), (2., 0.));
    assert_eq!(c.controls.len(), 1);
    assert_eq!(c.controls[0].value, 0.3);
}
