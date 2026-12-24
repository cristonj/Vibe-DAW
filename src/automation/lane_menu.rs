//! Automation point and lane commands anchored at the original click.

use super::*;
impl LaneEditor {
    pub(super) fn menu(
        &mut self,
        hit: &Response,
        plot: Plot,
        t: &mut Track,
        snap: Snap,
        meter: &MeterMap,
    ) {
        let id = hit.id.with("lane position");
        if let Some(pos) = crate::editor::menu::opening_position(hit) {
            match plot.nearest(t, pos) {
                // A click on one of several keeps them all.
                Some(p) if self.group.contains(&p) => {
                    self.selection = Some((t.channel_id(), self.target, p));
                }
                Some(p) => self.select(t, p),
                None => self.selection = None,
            }
            hit.ctx
                .data_mut(|d| d.insert_temp(id, plot.point(pos, snap, meter)));
        }
        crate::skin::context_menu(hit, |ui| {
            let Some(point) = ui.data(|d| d.get_temp::<Point>(id)) else {
                return;
            };
            let target = self.target;
            let empty = t
                .automation
                .lane(target)
                .is_none()
                .then_some("Lane is empty");
            let full = t
                .automation
                .lane(target)
                .is_some_and(|l| l.points.len() >= MAX_LANE_POINTS);
            if menu_item(ui, "Add point here", full.then_some("Point limit reached")) {
                self.insert(t, point);
            }
            if let Some(i) = self.selected(t) {
                let mut p = t.automation.lane(target).unwrap().points[i];
                let old = p;
                ui.ink_menu_button("Curve to next point", |ui| {
                    for (curve, name) in [
                        (Curve::Linear, "Linear"),
                        (Curve::Hold, "Hold"),
                        (Curve::EaseIn, "Ease in"),
                        (Curve::EaseOut, "Ease out"),
                        (Curve::Smooth, "Smooth"),
                    ] {
                        if ui.selectable_value(&mut p.curve, curve, name).clicked() {
                            ui.close();
                        }
                    }
                });
                number_entry(ui, "Set point value…", &mut p.value, target.range());
                if old.curve != p.curve {
                    let all = self.members(t);
                    let points = &mut t.automation.lane_mut(target).points;
                    for &k in &all {
                        points[k].curve = p.curve;
                    }
                    self.set_members(t, &all, i);
                } else if old != p {
                    self.move_group(t, p);
                }
                let name = if self.members(t).len() > 1 {
                    "Delete points"
                } else {
                    "Delete point"
                };
                if menu_item(ui, name, None) {
                    self.remove(t);
                }
            }
            if menu_item(ui, "Reset lane", empty) {
                let base = target.base(t);
                for p in t.automation.lane_mut(target).points.iter_mut() {
                    p.value = base;
                }
                self.selection = None;
            }
            if menu_item(ui, "Clear lane", empty) {
                t.automation.clear(target);
                self.selection = None;
            }
        });
    }
}

impl LaneEditor {
    pub(super) fn pick(&mut self, ui: &mut Ui, t: &Track, tabs: bool) {
        let name = match self.target {
            Target::EqGain(i) => {
                t.fx.eq
                    .get(i as usize)
                    .map(|b| format!("EQ {}  {}  {:.0} Hz", i + 1, b.kind.display_name(), b.freq))
            }
            Target::Plugin(slot, id) => t.inserts.iter().find(|s| s.id.0 == slot.0).and_then(|s| {
                let e = crate::plugins::lookup(&s.uid)?;
                let k = e.controls.iter().find(|k| k.id == id)?;
                Some(format!("{} / {}", s.name, k.name))
            }),
            _ => None,
        };
        let name = name.as_deref().unwrap_or(self.target.label());
        let hit = ui
            .add_sized(
                [if tabs { 66. } else { 149. }, 27.],
                InkButton::new(if tabs { "More" } else { name })
                    .truncate()
                    .dropdown(),
            )
            .on_hover_text(name);
        if ui
            .data(|d| d.get_temp::<bool>(Id::new("capture parameters")))
            .unwrap_or(false)
        {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&hit));
        }
        Popup::menu(&hit)
            .width(266.)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let mut options: Vec<_> = Target::ALL
                    .into_iter()
                    .chain(Target::MORE)
                    .map(|v| (v, v.label().to_owned()))
                    .collect();
                for (i, send) in t.routing.sends.iter().enumerate().skip(2) {
                    if send.0.is_some() {
                        options.push((Target::send(i), Target::send(i).label().to_owned()));
                    }
                }
                for (i, b) in t.fx.eq.iter().enumerate() {
                    // A pass filter ignores gain. Keep only a lane it already has.
                    if !b.kind.uses_gain() && t.automation.lane(Target::EqGain(i as u8)).is_none() {
                        continue;
                    }
                    options.push((
                        Target::EqGain(i as u8),
                        format!("EQ {}  {}  {:.0} Hz", i + 1, b.kind.display_name(), b.freq),
                    ));
                }
                for slot in &t.inserts {
                    if let Some(e) = crate::plugins::lookup(&slot.uid) {
                        for k in &e.controls {
                            options.push((
                                Target::Plugin(slot.id.into(), k.id),
                                format!("{} / {}", slot.name, k.name),
                            ));
                        }
                    }
                }
                for lane in t.automation.lanes() {
                    if !options.iter().any(|x| x.0 == lane.target) {
                        options.push((lane.target, format!("{:?} (unavailable)", lane.target)));
                    }
                }
                let id = ui.id().with("filter");
                let mut q = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
                ui.add(input_box(
                    TextEdit::singleline(&mut q)
                        .hint_text(RichText::new("Search parameters").color(DIM)),
                    true,
                ));
                let filter = q.to_lowercase();
                ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    for (v, n) in options {
                        if n.to_lowercase().contains(&filter)
                            && ui
                                .add(InkButton::selectable(self.target == v, &n).truncate())
                                .on_hover_text(&n)
                                .clicked()
                        {
                            self.target = v;
                            self.selection = None;
                            q.clear();
                            ui.close();
                        }
                    }
                });
                ui.data_mut(|d| d.insert_temp(id, q));
            });
    }
    pub(super) fn commands(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        i: usize,
        span: (f32, f32),
        status: &mut String,
    ) -> bool {
        let mut learn = false;
        let id = Id::new("automation clipboard");
        let target = self.target;
        let tools = ui.add(InkButton::new("Lane tools").dropdown());
        if ui
            .data(|d| d.get_temp::<bool>(Id::new("capture tools")))
            .unwrap_or(false)
        {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&tools));
        }
        Popup::menu(&tools)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                learn = menu_item(ui, "Learn controller", None);
                let Some(a) = p.lanes_mut(i) else { return };
                let lane = a.lane(target);
                if ui
                    .add_enabled(lane.is_some(), InkButton::new("Copy lane"))
                    .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(id, lane.unwrap().clone()));
                    ui.close();
                }
                if let Some(src) = ui.data(|d| d.get_temp::<AutomationLane>(id))
                    && menu_item(ui, "Paste lane", None)
                {
                    let dest = a.lane_mut(target);
                    dest.points = src.points;
                    dest.bypass = src.bypass;
                    if target != src.target {
                        for pt in dest.points.iter_mut() {
                            pt.value = target.value(src.target.normalize(pt.value));
                        }
                    }
                    self.selection = None;
                }
                if a.lane(target).is_none() {
                    return;
                }
                let key = ui.id().with("range");
                let mut fields = (ui.data(|d| d.get_temp::<[f32; 4]>(key)))
                    .unwrap_or([span.0, span.1, span.0, 1.]);
                Grid::new("lane values")
                    .num_columns(2)
                    .spacing(vec2(12., 6.))
                    .show(ui, |ui| {
                        let [from, until, to, thin] = &mut fields;
                        ui.spacing_mut().interact_size = vec2(68., 26.);
                        for (name, v) in [("From", from), ("Until", until), ("Move to", to)] {
                            ui.label(name);
                            crate::editor::position_field(ui, v, 0.0..=MAX_BEATS, &p.meter);
                            ui.end_row();
                        }
                        ui.label("Thin within");
                        ui.add(
                            DragValue::new(thin)
                                .speed(0.05)
                                .range(0.0..=20.)
                                .max_decimals(1)
                                .suffix("%"),
                        )
                        .on_hover_text("How far the curve may move, as a share of its range");
                        ui.end_row();
                    });
                ui.data_mut(|d| d.insert_temp(key, fields));
                let [start, end, at, tol] = fields;
                let mut next = p.clone();
                let result = if menu_item(ui, "Move range", None) {
                    crate::edit::transform_lane(
                        &mut next,
                        i,
                        i,
                        target,
                        crate::edit::LaneTransform {
                            range: start..end,
                            at,
                            time_scale: 1.,
                            value_scale: 1.,
                            offset: 0.,
                            copy: false,
                        },
                    )
                } else if menu_item(ui, "Thin points", None) {
                    let (low, high) = target.range().into_inner();
                    crate::edit::thin_lane(&mut next, i, target, tol / 100. * (high - low))
                } else {
                    return;
                };
                match result {
                    Ok(msg) => {
                        *p = next;
                        self.selection = None;
                        *status = msg
                    }
                    Err(e) => *status = e.to_string(),
                }
            });
        learn
    }
}

#[test]
fn point_curve_survives_value_and_time_changes() {
    let mut editor = LaneEditor::default();
    let mut track = Track::new("Voice", Sound::Keys);
    let mut point = Point {
        beat: 1.,
        value: -10.,
        curve: Curve::Hold,
    };
    editor.insert(&mut track, point);
    point.beat = 2.;
    point.value = -15.;
    editor.move_point(&mut track, point);
    assert_eq!(editor.selected(&track), Some(1));
    editor.insert(&mut track, Point::new(4., 0.));
    assert_eq!(track.automation.read(editor.target, 3.), Some(-15.));
}
