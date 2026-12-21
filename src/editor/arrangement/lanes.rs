use super::*;
use crate::edit;
#[derive(Clone, Default)]
pub(super) struct Range {
    pub span: Option<(f32, f32)>,
    ripple: bool,
    clipboard: Option<edit::Section>,
    pub lane: bool,
    anchor: Option<f32>,
    key: String,
}
impl Range {
    pub fn gesture(&mut self, hit: &Response, m: &MeterMap, x: f32, scale: f32) -> bool {
        if hit.drag_started() && hit.ctx.input(|i| i.modifiers.shift) {
            self.anchor = hit.ctx.input(|i| {
                i.pointer
                    .press_origin()
                    .map(|p| ((p.x - x) / scale).max(0.))
            })
        }
        let Some(a) = self.anchor else { return false };
        if let Some(pos) = hit.interact_pointer_pos() {
            let b = ((pos.x - x) / scale).clamp(0., MAX_BEATS);
            self.span = Some((
                m.bar_start(m.bar_at(a.min(b))),
                m.bar_end(m.bar_at(a.max(b))).min(MAX_BEATS),
            ));
        }
        if hit.drag_stopped() || !hit.ctx.input(|i| i.pointer.primary_down()) {
            self.anchor = None
        }
        true
    }
    pub fn menu(&mut self, ui: &mut Ui, s: &mut Studio) {
        ui.add(switch(&mut self.lane, "Tempo and key lane", MINT));
        if menu::clicked(ui, "Find and replace") {
            ui.ctx()
                .data_mut(|d| d.insert_temp(Id::new("find-song"), true));
        }
        if menu::clicked(ui, "Check song") {
            ui.ctx()
                .data_mut(|d| d.insert_temp(Id::new("check-song"), true));
        }
        ui.separator();
        let (a, b) = self
            .span
            .unwrap_or((s.project.loop_start, s.project.loop_end));
        let m = &s.project.meter;
        let bar = m.bar_at(a);
        let count = m.bar_before(b).saturating_sub(bar) + 1;
        label(ui, &format!("Bars {bar} to {}", bar + count - 1));
        label(ui, "Shift-drag ruler to select bars");
        ui.add(switch(&mut self.ripple, "Ripple", MINT));
        for (name, op) in [
            ("Cut section", 0),
            ("Copy section", 1),
            ("Paste at playhead", 2),
            ("Duplicate section", 3),
            ("Delete section", 4),
            ("Insert empty bars", 5),
            ("Loop selection", 6),
            ("Export selection…", 7),
            ("Clear selection", 8),
        ] {
            if menu::item(
                ui,
                name,
                "",
                (op == 2 && self.clipboard.is_none()).then_some("Copy a section first"),
            ) {
                let beat = s.beat;
                if op == 7 {
                    audio::jobs::export(ui.ctx(), s, a, b);
                    return;
                }
                if op == 8 {
                    self.span = None;
                    return;
                }
                s.arrange_edit(|p| match op {
                    0 | 1 => {
                        self.clipboard = Some(if op == 0 {
                            edit::cut_section(p, &[], a, b, self.ripple)?
                        } else {
                            edit::copy_section(p, &[], a, b)?
                        });
                        Ok(name.into())
                    }
                    2 => edit::paste_section(
                        p,
                        &[],
                        beat,
                        self.clipboard.as_ref().unwrap(),
                        self.ripple,
                    ),
                    3 => edit::duplicate_section(p, &[], a, b, self.ripple),
                    4 => edit::delete_section(p, &[], a, b, self.ripple),
                    5 => edit::ripple_bars(p, bar, count as i32),
                    _ => edit::set_loop(p, a, b, true),
                });
            }
        }
    }
    pub fn draw(&mut self, ui: &mut Ui, s: &mut Studio, left: f32, ppb: f32) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.), Sense::hover());
        let x0 = r.left() + left - s.lane.offset;
        let body = Rect::from_min_max(r.min + vec2(left, 0.), r.max);
        let p = ui.painter_at(body);
        p.rect_filled(body, 3., BASE);
        let x = |beat: f32| x0 + beat * ppb;
        let at = |pos: Pos2| {
            snap_at(&s.project.meter, 0., (pos.x - x0) / ppb, s.snap).clamp(0., MAX_BEATS)
        };
        let y = |bpm: f32| r.top() + 37. - (bpm - 30.) * 32. / 270.;
        let tempo = |pos: Pos2| {
            (30. + (r.top() + 37. - pos.y) * 270. / 32.)
                .clamp(30., 300.)
                .round()
        };
        if left > 75. {
            text(
                ui.painter(),
                r.min + vec2(9., 12.),
                Align2::LEFT_CENTER,
                "Tempo / key",
                12.,
                DIM,
            );
            text(
                ui.painter(),
                r.min + vec2(9., 34.),
                Align2::LEFT_CENTER,
                format!("{} BPM", s.project.bpm),
                11.,
                FG,
            );
        }
        let hit = ui.interact(body, ui.id().with("changes"), Sense::click());
        let mut change = None;
        let mut key_change = None;
        if hit.double_clicked()
            && let Some(pos) = hit.interact_pointer_pos()
        {
            change = Some((None, at(pos), Some(tempo(pos)), false))
        }
        hit.context_menu(|ui| {
            let opening = menu::opening_position(&hit);
            let b = ui.ctx().data_mut(|d| {
                let b = d.get_temp_mut_or_default::<f32>(hit.id);
                if let Some(pos) = opening {
                    *b = at(pos)
                }
                *b
            });
            if menu::clicked(ui, "Add tempo point") {
                change = Some((
                    None,
                    b,
                    Some(s.project.clock().bpm_at(b.into()) as f32),
                    false,
                ))
            }
            field(ui, &mut self.key, 130., 24);
            if menu::clicked(ui, "Set key here") {
                key_change = Some((b, Some(self.key.clone())))
            }
        });
        let mut prev = pos2(x0, y(s.project.bpm));
        for (i, t) in s.project.tempo.iter().enumerate() {
            let pos = pos2(x(t.beat), y(t.bpm));
            if !t.ramp {
                line(&p, prev, pos2(pos.x, prev.y), DIM);
                prev.x = pos.x;
            }
            line(&p, prev, pos, MINT);
            prev = pos;
            if !body.contains(pos) {
                continue;
            }
            p.circle_filled(pos, 4., MINT);
            text(
                &p,
                pos + vec2(6., if pos.y < r.top() + 17. { 10. } else { -10. }),
                Align2::LEFT_CENTER,
                format!("{}", t.bpm),
                11.,
                FG,
            );
            let h = ui.interact(
                Rect::from_center_size(pos, vec2(13., 14.)),
                hit.id.with(i),
                Sense::click_and_drag(),
            );
            if (h.dragged() || h.drag_stopped())
                && let Some(dest) = h.interact_pointer_pos()
            {
                p.circle_filled(dest, 4., AMBER);
                if h.drag_stopped() {
                    change = Some((Some(t.beat), at(dest), Some(tempo(dest)), t.ramp))
                }
            }
            h.context_menu(|ui| {
                if menu::clicked(ui, if t.ramp { "Step" } else { "Ramp here" }) {
                    change = Some((None, t.beat, Some(t.bpm), !t.ramp))
                }
                if menu::clicked(ui, "Delete tempo") {
                    change = Some((None, t.beat, None, false))
                }
            });
        }
        line(&p, prev, pos2(body.right(), prev.y), MINT);
        for (i, t) in s.project.keys.iter().enumerate() {
            let pos = pos2(x(t.beat), r.bottom() - 10.);
            text(&p, pos, Align2::LEFT_CENTER, &t.key, 12., AMBER);
            ui.interact(
                Rect::from_min_size(pos - vec2(0., 8.), vec2(55., 16.)).intersect(body),
                hit.id.with(("key", i)),
                Sense::click(),
            )
            .context_menu(|ui| {
                if menu::clicked(ui, "Remove key change") {
                    key_change = Some((t.beat, None))
                }
            });
        }
        if let Some((old, b, bpm, ramp)) = change {
            s.arrange_edit(|p| {
                if let Some(old) = old {
                    edit::tempo(p, old, None, false, false)?;
                }
                edit::tempo(p, b, bpm, ramp, false)
            });
        }
        if let Some((b, key)) = key_change {
            s.arrange_edit(|p| edit::key(p, b, key.as_deref()));
        }
    }
}
#[derive(Clone, Default)]
struct Search {
    from: String,
    to: String,
    pitch: u8,
    target: u8,
}
pub(super) fn windows(ui: &mut Ui, s: &mut Studio) {
    let ctx = ui.ctx();
    for (name, title) in [
        ("find-song", "Find and replace"),
        ("check-song", "Check song"),
    ] {
        let id = Id::new(name);
        let mut open = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        if open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.data_mut(|d| d.insert_temp(id, false));
            open = false;
        }
        if !open {
            continue;
        }
        let mut v = ctx.data(|d| d.get_temp::<Search>(id)).unwrap_or_default();
        let mut jump = None;
        Window::new(title)
            .open(&mut open)
            .default_width(360.)
            .show(ctx, |ui| {
                let mut results = vec![];
                if name == "find-song" {
                    ui.horizontal(|ui| {
                        label(ui, "Find");
                        field(ui, &mut v.from, 110., 80);
                        label(ui, "With");
                        field(ui, &mut v.to, 125., 80);
                    });
                    if ui.ink_button("Replace names and lyrics").clicked() {
                        s.arrange_edit(|p| edit::replace_text(p, &v.from, &v.to));
                    }
                    ui.horizontal(|ui| {
                        for n in [&mut v.pitch, &mut v.target] {
                            ui.add(DragValue::new(n).range(0..=127));
                            label(ui, &pitch_name(*n));
                        }
                        if ui.ink_button("Replace pitch").clicked() {
                            s.arrange_edit(|p| edit::replace_pitch(p, v.pitch, v.target));
                        }
                    });
                    for (i, t) in s.project.tracks.iter().enumerate() {
                        if !v.from.is_empty() && t.name.contains(&v.from) {
                            results.push((t.name.clone(), Some(i), 0.))
                        }
                        for c in &t.clips {
                            if if v.from.is_empty() {
                                c.notes.iter().any(|n| n.pitch == v.pitch)
                            } else {
                                c.name.contains(&v.from)
                            } {
                                results.push((format!("{} · {}", t.name, c.name), Some(i), c.start))
                            }
                        }
                    }
                    for c in &s.project.cues {
                        if !v.from.is_empty() && c.text.contains(&v.from) {
                            results.push((c.text.clone(), None, c.start))
                        }
                    }
                } else {
                    let mut seen = std::collections::HashSet::new();
                    for msg in edit::problems(&s.project) {
                        if !seen.insert(msg.clone()) {
                            continue;
                        }
                        let i = msg.strip_prefix("Track ").and_then(|tail| {
                            tail.split_whitespace()
                                .next()?
                                .parse::<usize>()
                                .ok()?
                                .checked_sub(1)
                        });
                        let b = msg
                            .rsplit_once("at bar ")
                            .and_then(|(_, tail)| tail.split_whitespace().next()?.parse().ok())
                            .map_or(0., |bar| s.project.meter.bar_start(bar));
                        results.push((msg, i, b))
                    }
                }
                if results.is_empty() {
                    label(ui, "No results")
                }
                ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    for (msg, i, b) in results {
                        if ui.add(InkButton::new(msg).wrap()).clicked() {
                            jump = Some((i, b))
                        }
                    }
                });
            });
        if let Some((i, b)) = jump {
            if let Some(i) = i {
                let j = s.project.tracks[i]
                    .clips
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.start >= b)
                    .min_by(|(_, a), (_, b)| a.start.total_cmp(&b.start))
                    .map(|(j, _)| j);
                s.select(i, j)
            }
            s.seek(b);
            let (_, ppb, _) = s.arrangement_scale(ui.available_width());
            s.lane.offset = (b * ppb - 40.).max(0.);
            open = false
        }
        ctx.data_mut(|d| {
            d.insert_temp(id, open);
            d.insert_temp(id, v);
        });
    }
}
