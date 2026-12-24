use super::*;
use crate::edit;
#[derive(Clone, Default)]
pub(super) struct Range {
    pub pan: Option<Pos2>,
    pub scroll_y: f32,
    loop_drag: bool,
    ripple: bool,
    clipboard: Option<edit::Section>,
    pub lane: bool,
    anchor: Option<f32>,
    key: String,
    /// The tempos the lane spans, kept still while a point is dragged.
    scale: Option<(f32, f32)>,
    /// Where a tempo point was picked up.
    grip: f32,
    /// The tempo being typed in, by its beat, and whether it has the cursor yet.
    typing: Option<(f32, bool)>,
}
/// The tempos in a song with room above and below, at least 40 BPM in all.
fn tempo_scale(p: &Project) -> (f32, f32) {
    let all = p.tempo.iter().map(|t| t.bpm).chain([p.bpm]);
    let (low, high) = all.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
    let room = ((40. - (high - low)) / 2.).max(5.);
    (low - room, high + room)
}
fn bar_range(m: &MeterMap, a: f32, b: f32) -> (f32, f32) {
    let first = m.bar_at(a.min(b)).min(m.bar_before(MAX_BEATS));
    let last = m.bar_before(a.max(b)).max(first);
    (m.bar_start(first), m.bar_end(last).min(MAX_BEATS))
}

#[test]
fn range_snaps_both_ways_without_an_extra_bar_at_the_boundary() {
    let m = MeterMap::default();
    assert_eq!(bar_range(&m, 1., 8.), (0., 8.));
    assert_eq!(bar_range(&m, 8., 1.), (0., 8.));
    assert_eq!(bar_range(&m, 4., 4.), (4., 8.));
}

// A horizontal wash keeps the grid readable. The stronger top edge marks the loop lane.
pub(super) fn wash(p: &Painter, rect: Rect, strength: f32) {
    let mut mesh = Mesh::default();
    let drift = brand_phase(p.ctx(), Id::new("range wash"));
    for i in 0..=8 {
        let t = i as f32 / 8.;
        let color = brand(t + (drift - 0.5) * 0.32).gamma_multiply(strength);
        for y in [rect.top(), rect.bottom()] {
            mesh.colored_vertex(pos2(rect.left() + rect.width() * t, y), color);
        }
        if i > 0 {
            let k = i * 2;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k, k - 1, k + 1);
        }
    }
    p.add(mesh);
}

impl Range {
    pub fn gesture(&mut self, hit: &Response, s: &mut Studio, x: f32, scale: f32) -> bool {
        if hit.drag_started_by(PointerButton::Primary) {
            self.anchor = hit.ctx.input(|i| {
                let origin = i.pointer.press_origin()?;
                self.loop_drag = !i.modifiers.shift && origin.y >= hit.rect.bottom() - 9.;
                (self.loop_drag || i.modifiers.shift).then_some(((origin.x - x) / scale).max(0.))
            });
        }
        let Some(a) = self.anchor else { return false };
        if let Some(pos) = hit.interact_pointer_pos() {
            let b = ((pos.x - x) / scale).clamp(0., MAX_BEATS);
            s.selected_range = Some(bar_range(&s.project.meter, a, b));
        }
        if hit.drag_stopped_by(PointerButton::Primary) {
            if self.loop_drag
                && let Some((a, b)) = s.selected_range
            {
                s.arrange_edit(|p| edit::set_loop(p, a, b, true));
            }
            self.anchor = None;
        } else if !hit.ctx.input(|i| i.pointer.primary_down()) {
            self.anchor = None;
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
        let (a, b) = s
            .selected_range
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
                    audio::jobs::export(s, a, b);
                    return;
                }
                if op == 8 {
                    s.selected_range = None;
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
            s.arrange_grid()
                .snap(&s.project.meter, 0., (pos.x - x0) / ppb)
                .clamp(0., MAX_BEATS)
        };
        let (low, high) = self.scale.unwrap_or_else(|| tempo_scale(&s.project));
        let y = |bpm: f32| r.top() + 37. - (bpm - low) * 32. / (high - low);
        let tempo = |pos: Pos2| {
            (low + (r.top() + 37. - pos.y) * (high - low) / 32.)
                .clamp(30., 300.)
                .round()
        };
        let now = |beat: f32| {
            let bpm = s.project.clock().bpm_at(beat.into()) as f32;
            (bpm * 100.).round() / 100.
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
                format!("{} BPM", now(s.cursor_beat())),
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
            let beat = at(pos);
            change = Some((None, beat, Some(now(beat)), false));
            self.typing = Some((beat, true));
        }
        crate::skin::context_menu(&hit, |ui| {
            let opening = menu::opening_position(&hit);
            let b = ui.ctx().data_mut(|d| {
                let b = d.get_temp_mut_or_default::<f32>(hit.id);
                if let Some(pos) = opening {
                    *b = at(pos)
                }
                *b
            });
            if menu::clicked(ui, "Add tempo point") {
                change = Some((None, b, Some(now(b)), false))
            }
            field(ui, &mut self.key, 130., 24);
            if menu::clicked(ui, "Set key here") {
                key_change = Some((b, Some(self.key.clone())))
            }
        });
        let mut prev = pos2(x0, y(s.project.bpm));
        let mut dragging = false;
        let opening = crate::model::TempoChange {
            beat: 0.,
            bpm: s.project.bpm,
            ramp: false,
        };
        // A change on the first beat replaces the opening, so it has no point.
        let points = [opening].into_iter().chain(s.project.tempo.iter().cloned());
        for (i, t) in points.enumerate() {
            let first = i == 0;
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
                && let Some(mut dest) = h.interact_pointer_pos()
            {
                dragging = true;
                if first {
                    dest.x = x0;
                }
                let fine = ui.input(|i| i.modifiers.shift);
                if h.drag_started() {
                    self.grip = ui.input(|i| i.pointer.press_origin()).unwrap_or(dest).y;
                }
                let bpm = if fine {
                    ((t.bpm + (self.grip - dest.y) * 0.1) * 10.)
                        .round()
                        .clamp(300., 3000.)
                        / 10.
                } else {
                    tempo(dest)
                };
                dest.y = y(bpm).clamp(r.top() + 5., r.top() + 37.);
                p.circle_filled(dest, 4., AMBER);
                text(
                    ui.painter(),
                    dest + vec2(9., 0.),
                    Align2::LEFT_CENTER,
                    format!("{bpm} BPM"),
                    12.,
                    AMBER,
                );
                if h.drag_stopped() {
                    let beat = if first { 0. } else { at(dest) };
                    change = Some(((!first).then_some(t.beat), beat, Some(bpm), t.ramp))
                }
            }
            if h.double_clicked() {
                self.typing = Some((t.beat, true));
            }
            crate::skin::context_menu(&h, |ui| {
                if menu::clicked(ui, "Type a tempo") {
                    self.typing = Some((t.beat, true));
                }
                if first {
                    return;
                }
                if menu::clicked(ui, if t.ramp { "Step" } else { "Ramp here" }) {
                    change = Some((None, t.beat, Some(t.bpm), !t.ramp))
                }
                if menu::clicked(ui, "Delete tempo") {
                    change = Some((None, t.beat, None, false))
                }
            });
        }
        line(&p, prev, pos2(body.right(), prev.y), MINT);
        self.scale = dragging.then_some((low, high));
        if let Some((beat, fresh)) = self.typing {
            let point = s.project.tempo.iter().find(|t| t.beat == beat);
            let mut bpm = point.map_or(s.project.bpm, |t| t.bpm);
            if beat > 0. && point.is_none() {
                // A new point arrives with the next frame.
                self.typing = change.as_ref().map(|_| (beat, true));
            } else {
                let at = pos2(
                    x(beat).clamp(body.left(), (body.right() - 64.).max(body.left())),
                    r.top() + 8.,
                );
                let mut cell = ui.new_child(
                    UiBuilder::new()
                        .id_salt("type tempo")
                        .max_rect(Rect::from_min_size(at, vec2(64., 24.))),
                );
                let ramp = point.is_some_and(|t| t.ramp);
                if fresh {
                    let field = cell.next_auto_id();
                    cell.memory_mut(|m| m.request_focus(field));
                }
                let field = cell.add(
                    DragValue::new(&mut bpm)
                        .range(crate::model::BPM)
                        .max_decimals(2)
                        .update_while_editing(false),
                );
                if field.changed() {
                    change = Some((None, beat, Some(bpm), ramp));
                }
                self.typing = (fresh || field.has_focus()).then_some((beat, false));
            }
        }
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
        let find = name == "find-song";
        let requested = ctx.data_mut(|d| d.remove_temp::<bool>(id)).unwrap_or(false);
        let mut open = requested || (find && s.floating.find.open);
        if open && !Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if find {
                s.floating.find.open = false;
            }
            open = false;
        }
        if !open {
            continue;
        }
        let session = ctx
            .data(|d| d.get_temp::<u64>(Id::new("floating session")))
            .unwrap_or_default();
        let draft = id.with(session);
        let mut v = ctx
            .data(|d| d.get_temp::<Search>(draft))
            .unwrap_or_default();
        let mut jump = None;
        let mut state = s.floating.find;
        let content = |ui: &mut Ui| {
            let mut results = vec![];
            let key = s.project.key.clone();
            if find {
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
                        label(ui, &pitch_name_in(*n, &key));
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
        };
        if find {
            state.open = open;
            if requested {
                state.collapsed = false;
            }
            crate::studio::floating_window(
                ctx,
                id,
                title,
                &mut state,
                vec2(392., 344.),
                true,
                content,
            );
            open = state.open;
        } else {
            Window::new(title)
                .open(&mut open)
                .default_width(360.)
                .show(ctx, content);
        }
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
            if !find || !state.pinned {
                open = false;
            }
        }
        if find {
            state.open = open;
            s.floating.find = state;
        }
        ctx.data_mut(|d| {
            if !find {
                d.insert_temp(id, open);
            }
            d.insert_temp(draft, v);
        });
    }
}
