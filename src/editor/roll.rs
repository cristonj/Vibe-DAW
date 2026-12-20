//! Piano roll and drum step grid with shared note gestures and auditioning.

use super::*;

impl Studio {
    pub(super) fn roll(&mut self, ui: &mut Ui, drums: bool) {
        let accent = color(self.track);
        let length = self.selected().unwrap().length;
        let (mut dur, mut vel) = self
            .note
            .and_then(|i| self.selected()?.notes.get(i))
            .map_or((self.length, self.velocity), |n| (n.duration, n.velocity));
        ui.horizontal(|ui| {
            let snap = ui.add(
                InkButton::new(format!("1/{}", (4. / self.snap) as u32))
                    .min_size(vec2(63., 0.))
                    .dropdown(),
            );
            Popup::menu(&snap).width(snap.rect.width()).show(|ui| {
                for n in [4, 8, 16, 32] {
                    ui.ink_selectable_value(&mut self.snap, 4. / n as f32, format!("1/{n}"));
                }
            });
            if !drums {
                if ui.ink_small_button("−12").clicked() {
                    self.pitch_top = (self.pitch_top - 12).max(8);
                    self.roll_focus = true
                }
                if ui.ink_small_button("+12").clicked() {
                    self.pitch_top = (self.pitch_top + 12).min(127);
                    self.roll_focus = true
                }
                label(ui, "Length");
                ui.add(
                    DragValue::new(&mut dur)
                        .range(MIN_NOTE_BEATS..=MAX_BEATS)
                        .clamp_existing_to_range(false)
                        .max_decimals(3)
                        .speed(0.05),
                );
            }
            label(ui, "Vel");
            velocity_slider(ui, &mut vel, accent);
            if self.note.is_some() {
                if ui.ink_small_button("Delete note").clicked() {
                    self.delete_selection()
                }
            } else if ui.available_width() > 195. {
                label(
                    ui,
                    if drums {
                        "Click a step to toggle"
                    } else {
                        "Click to write · right-click for options"
                    },
                )
            }
        });
        if let Some(i) = self.note {
            if let Some(n) = self.selected().and_then(|c| c.notes.get(i))
                && (dur, vel) != (n.duration, n.velocity)
            {
                let change_duration = dur != n.duration;
                let change_velocity = vel != n.velocity;
                let ids = self.note_indices();
                let clip = self.selected_mut().unwrap();
                for i in ids {
                    let n = &mut clip.notes[i];
                    if change_duration {
                        n.duration = dur;
                    }
                    if change_velocity {
                        n.velocity = vel;
                    }
                }
            }
        } else {
            self.length = dur;
            self.velocity = vel
        }
        let lanes = if drums {
            // Keep an imported lane editable even after its last hit is toggled off.
            for lane in drum_rows(self.selected().unwrap()) {
                if !self.drum_lanes.iter().any(|r| r.0 == lane.0) {
                    self.drum_lanes.push(lane)
                }
            }
            self.drum_lanes.clone()
        } else {
            Vec::new()
        };
        let rows = if drums { lanes.len() } else { 128 };
        let key = if drums { 78. } else { 55. };
        let width = ui.available_width() - 10.;
        let ppb = ((width - key) / length).max(if drums {
            18. / self.snap
        } else {
            7. / self.snap
        });
        let w = key + ppb * length;
        let h = ui.available_height() - if w > width + 1. { 12. } else { 1. };
        let row = if drums {
            ((h - 19.) / rows as f32).max(15.)
        } else {
            ((h - 19.) / 14.).clamp(15., 23.)
        };
        let mut scroll = ScrollArea::both().id_salt(("roll", self.track, self.clip, drums));
        if self.roll_focus {
            scroll = scroll.vertical_scroll_offset(if drums {
                0.
            } else {
                (127 - self.pitch_top) as f32 * row
            });
            self.roll_focus = false;
        }
        let mut audition = None;
        let origin = self.selected().unwrap().start;
        let meter = self.transport_meter().clone();
        let scale = tools::scale(&self.project.key);
        let result = scroll.show_viewport(ui, |ui, viewport| {
            let (outer, _) =
                ui.allocate_exact_size(vec2(w, row * rows as f32 + 19.), Sense::hover());
            let r = Rect::from_min_max(outer.min + vec2(0., 19.), outer.max);
            let top = outer.top() + viewport.top();
            let fixed = r.left() + viewport.left();
            let ruler = Rect::from_min_max(pos2(fixed + key, top), pos2(r.right(), top + 19.));
            let view = Rect::from_min_max(pos2(fixed, top + 19.), r.max);
            let x0 = r.left() + key;
            let keys = ui.painter().with_clip_rect(ui.clip_rect().intersect(view));
            let grid = Rect::from_min_max(pos2(fixed + key, top + 19.), r.max);
            let p = keys.with_clip_rect(keys.clip_rect().intersect(grid));
            let response = ui
                .interact(grid, ui.id().with("write"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::Crosshair);
            let pitch_at = |i: usize| {
                if drums { lanes[i].0 } else { (127 - i) as u8 }
            };
            for i in 0..rows {
                let y = r.top() + row * i as f32;
                if y + row < view.top() || y > ui.clip_rect().bottom() {
                    continue;
                }
                let n = pitch_at(i);
                let dark = matches!(n % 12, 1 | 3 | 6 | 8 | 10) && !drums;
                let k = Rect::from_min_size(pos2(fixed, y), vec2(key - 2., row - 0.8));
                let hit = ui
                    .interact(
                        k.intersect(view),
                        ui.id().with(("piano", n)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if hit.clicked() {
                    audition = Some((n, self.velocity))
                }
                keys.rect_filled(
                    k,
                    1.5,
                    if hit.hovered() {
                        accent
                    } else if drums {
                        RAISED
                    } else if dark {
                        BASE
                    } else {
                        Color32::from_rgb(181, 184, 200)
                    },
                );
                let name = if drums {
                    lanes.get(i).unwrap().1.clone()
                } else {
                    pitch_name(n)
                };
                anchored_text(
                    &keys,
                    k.left_center() + vec2(8., 0.),
                    Align::Min,
                    &name,
                    bold(11.5),
                    if (dark || drums) && !hit.hovered() {
                        FG
                    } else {
                        BASE
                    },
                );
                p.rect_filled(
                    Rect::from_min_size(pos2(x0, y), vec2(w - key, row - 0.7)),
                    0.,
                    if !drums && scale.is_some_and(|s| s[n as usize % 12]) {
                        ACCENT.gamma_multiply(0.12)
                    } else if dark {
                        BASE
                    } else {
                        Color32::from_rgb(33, 35, 45)
                    },
                );
            }
            let left = origin + ((p.clip_rect().left() - x0) / ppb).max(0.);
            let right = origin + ((p.clip_rect().right() - x0) / ppb).min(length);
            let bars = meter.bar_at(left)..=meter.bar_before(right);
            for bar in bars.clone() {
                let start = meter.bar_start(bar);
                let from = start.max(origin);
                let end = meter.bar_end(bar).min(origin + length);
                let unit = meter.signature_at(start).unit();
                let first = ((left - from) / self.snap).max(0.) as u32;
                let last = ((right.min(end) - from) / self.snap).ceil() as u32;
                for step in first..last {
                    let q = from + step as f32 * self.snap;
                    let x = x0 + ppb * (q - origin);
                    if drums {
                        let size = ppb * self.snap.min(end - q);
                        let shade = if ((q - start) / unit) as u32 % 2 == 1 {
                            BORDER
                        } else {
                            RAISED
                        };
                        let inset = 2_f32.min(size / 4.);
                        for i in 0..rows {
                            p.rect_filled(
                                Rect::from_min_size(
                                    pos2(x + inset, r.top() + row * i as f32 + 2.),
                                    vec2(size - 2. * inset, row - 4.),
                                ),
                                0.,
                                shade,
                            );
                        }
                    } else {
                        let shade = if q == start {
                            DIM
                        } else if (q - start) % unit == 0. {
                            BORDER
                        } else {
                            RAISED
                        };
                        line(&p, pos2(x, r.top()), pos2(x, r.bottom()), shade);
                    }
                }
            }
            let c = self.selected().unwrap();
            let head = self.cursor_beat() - c.start;
            let mut remove = None;
            let mut edit = None;
            let mut selected = self.note;
            let mut ids = self.notes_selected.clone();
            if let Some(i) = selected {
                ids.insert(i);
            } else {
                ids.clear();
            }
            let band = selection::marquee(&response, &p);
            if band.is_some() {
                ids.clear();
                selected = None;
            }
            let mut command = None;
            let mut drag = self.drag;
            let mut lane_for = [-1_i32; 128];
            for (i, (pitch, _)) in lanes.iter().enumerate() {
                lane_for[*pitch as usize] = i as i32;
            }
            let visible = p.clip_rect();
            let start_beat = (visible.left() - x0 - 4.) / ppb;
            let end_beat = (visible.right() - x0) / ppb;
            if !drums && tools_ui::ghost_notes(ui.ctx()) {
                for (index, track) in self.project.tracks.iter().enumerate() {
                    if index == self.track || matches!(track.sound, Sound::Audio | Sound::Drums) {
                        continue;
                    }
                    for other in &track.clips {
                        if other.end() <= left || other.start >= right || other.muted {
                            continue;
                        }
                        for note in &other.notes {
                            let start = other.start + note.start;
                            let end = (start + note.duration).min(other.end()).min(right);
                            let start = start.max(left);
                            if start < end {
                                let y = r.top() + row * f32::from(127 - note.pitch);
                                let rect = Rect::from_min_max(
                                    pos2(x0 + (start - origin) * ppb, y + 2.),
                                    pos2(x0 + (end - origin) * ppb, y + row - 2.),
                                );
                                p.rect_filled(rect, 2., DIM.gamma_multiply(0.32));
                            }
                        }
                    }
                }
            }
            self.ghost.notes(
                &p,
                pos2(x0, r.top()),
                ppb,
                row,
                |pitch| {
                    if drums {
                        lane_for[pitch as usize]
                    } else {
                        127 - pitch as i32
                    }
                },
                drums.then_some(self.snap),
            );
            for (i, n) in c.notes.iter().enumerate() {
                let dragged = selected == Some(i) && drag.is_some();
                let duration = if drums { self.snap } else { n.duration };
                if !dragged && (n.start > end_beat || n.start + duration < start_beat) {
                    continue;
                }
                let lane = if drums {
                    lane_for[n.pitch as usize]
                } else {
                    127 - n.pitch as i32
                };
                if lane < 0 || lane >= rows as i32 {
                    continue;
                }
                let x = x0 + n.start * ppb;
                let box_w = (if drums {
                    self.snap
                        .min(meter.bar_end(meter.bar_at(origin + n.start)) - (origin + n.start))
                } else {
                    n.duration
                })
                .min(length - n.start)
                    * ppb;
                let rect = Rect::from_min_size(
                    pos2(x + 1., r.top() + row * lane as f32 + 1.),
                    vec2((box_w - 2.).max(3.), row - 2.),
                );
                if !dragged && !rect.intersects(visible) {
                    continue;
                }
                let hit = ui
                    .interact(
                        rect.intersect(grid),
                        ui.id().with(("note", i)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::Grab);
                if !drums && hit.hover_pos().is_some_and(|p| on_edge(rect, p, 5.)) {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                }
                if band.is_some_and(|b| b.intersects(rect)) {
                    ids.insert(i);
                    selected.get_or_insert(i);
                }
                if ids.contains(&i) {
                    p.rect_stroke(
                        rect.expand(1.),
                        0.,
                        Stroke::new(1.5_f32, ACCENT),
                        StrokeKind::Outside,
                    );
                }
                let col = if ids.contains(&i) || hit.hovered() {
                    FG
                } else {
                    shade(accent, 0.5 + n.velocity * 0.5)
                };
                if drums {
                    surface(
                        &p,
                        rect,
                        &[
                            col.lerp_to_gamma(FG, 0.18),
                            col,
                            col.lerp_to_gamma(BASE, 0.23),
                        ],
                    );
                    line(
                        &p,
                        rect.left_top(),
                        rect.right_top(),
                        col.lerp_to_gamma(FG, 0.42),
                    );
                } else {
                    p.rect_filled(rect, 0., col);
                }
                if !drums && rect.width() > 28. && row > 10. {
                    text(
                        &p,
                        rect.left_center() + vec2(4., 0.),
                        Align2::LEFT_CENTER,
                        pitch_name(n.pitch),
                        10.,
                        BASE,
                    )
                }
                note_menu::show(&hit, Some(n), &mut command, self);
                let m = ui.input(|i| i.modifiers);
                if drums && hit.clicked() && !(m.ctrl || m.command || m.shift) {
                    ids.clear();
                    remove = Some(i)
                } else if hit.clicked()
                    || hit.drag_started_by(PointerButton::Primary)
                    || hit.secondary_clicked()
                {
                    if hit.clicked() && (m.ctrl || m.command) {
                        if !ids.insert(i) {
                            ids.remove(&i);
                        }
                        selected = Some(i)
                            .filter(|k| ids.contains(k))
                            .or_else(|| ids.first().copied());
                    } else if hit.clicked()
                        && m.shift
                        && let Some(anchor) = selected
                    {
                        let a = c.notes[anchor].start;
                        let b = n.start;
                        ids.extend(
                            c.notes
                                .iter()
                                .enumerate()
                                .filter(|(_, v)| (a.min(b)..=a.max(b)).contains(&v.start))
                                .map(|(j, _)| j),
                        );
                    } else {
                        if hit.clicked() || !ids.contains(&i) {
                            ids.clear();
                            ids.insert(i);
                        }
                        selected = Some(i);
                    }
                    if hit.secondary_clicked() {
                        continue;
                    }
                    audition = Some((n.pitch, n.velocity));
                    let edge = !drums
                        && ui.input(|i| {
                            i.pointer
                                .press_origin()
                                .is_some_and(|a| on_edge(rect, a, 5.))
                        });
                    drag = Some((n.start, n.duration, if edge { 255 } else { n.pitch }));
                }
                if hit.dragged_by(PointerButton::Primary)
                    && let Some((start, duration, pitch)) = drag
                {
                    let d = ui.input(|i| {
                        i.pointer
                            .interact_pos()
                            .zip(i.pointer.press_origin())
                            .map(|(a, b)| a - b)
                            .unwrap_or_default()
                    });
                    let mut new = *n;
                    // A pitch-only gesture must preserve human timing, even
                    // for a pickup or a note closer to the end than one step.
                    let vertical = d.x.abs() < (self.snap * ppb * 0.5).clamp(3., 6.);
                    if pitch == 255 {
                        new.duration = if vertical {
                            duration
                        } else {
                            let q = origin + n.start;
                            let next = grid_cell(&meter, origin, q, self.snap).1;
                            let end = snap_at(&meter, origin, q + duration + d.x / ppb, self.snap);
                            (end.max(next) - q)
                                .min(length - n.start)
                                .max(MIN_NOTE_BEATS)
                        };
                    } else {
                        new.start = if vertical {
                            start
                        } else {
                            (snap_at(&meter, origin, origin + start + d.x / ppb, self.snap)
                                - origin)
                                .clamp(0., (length - self.snap.min(duration)).max(0.))
                        };
                        if !drums {
                            new.pitch =
                                (pitch as i32 - (d.y / row).round() as i32).clamp(0, 127) as u8
                        }
                    }
                    if n.pitch != new.pitch {
                        audition = Some((new.pitch, new.velocity))
                    }
                    edit = Some((i, new));
                }
            }
            self.drag = drag;
            self.note = selected;
            self.notes_selected = ids;
            note_menu::show(&response, None, &mut command, self);
            if let Some(cmd) = command {
                let pos = response
                    .ctx
                    .data(|d| d.get_temp::<Pos2>(response.id.with("here")))
                    .unwrap_or(grid.min);
                let beat =
                    grid_cell(&meter, origin, origin + (pos.x - x0) / ppb, self.snap).0 - origin;
                let pitch = pitch_at((((pos.y - r.top()) / row) as usize).min(rows - 1));
                self.note_command(cmd, &response.ctx, beat, pitch, &mut audition);
            } else if let Some(i) = remove {
                let removed = self.selected_mut().unwrap().notes.remove(i);
                self.ghost
                    .roll(removed.start, drums.then_some(removed.pitch), drums);
                self.note = None
            } else if let Some((i, n)) = edit {
                if self.notes_selected.len() > 1 {
                    let old = self.selected().unwrap().notes[i];
                    self.shift_notes(
                        n.start - old.start,
                        i16::from(n.pitch) - i16::from(old.pitch),
                        n.duration - old.duration,
                    );
                } else {
                    self.selected_mut().unwrap().notes[i] = n
                }
                self.ghost.roll(n.start, drums.then_some(n.pitch), drums);
            } else if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                let (left, right) =
                    grid_cell(&meter, origin, origin + (pos.x - x0) / ppb, self.snap);
                let b = left - origin;
                let lane = ((pos.y - r.top()) / row) as usize;
                if lane < rows && b >= 0. && b < length {
                    let n = pitch_at(lane);
                    let dur = if drums { right - left } else { self.length };
                    let vel = self.velocity;
                    self.notes_selected.clear();
                    let c = self.selected_mut().unwrap();
                    c.add(n, b, dur.min(length - b).max(MIN_NOTE_BEATS), vel);
                    self.note = (!drums).then_some(c.notes.len() - 1);
                    if right == meter.bar_end(meter.bar_at(left)) && right - origin < length {
                        self.ghost.roll(right - origin, None, drums);
                    } else {
                        self.ghost.roll(b, drums.then_some(n), drums);
                    }
                    audition = Some((n, vel))
                }
            }
            if head >= 0. && head < length {
                playhead(&p, x0 + head * ppb, r.top(), r.bottom())
            }
            let p = ui.painter();
            p.rect_filled(
                Rect::from_min_max(ruler.min - vec2(key, 0.), ruler.max),
                0.,
                PANEL,
            );
            let mut label_end = ruler.left() - 1.;
            for bar in bars {
                let start = meter.bar_start(bar);
                let sig = meter.signature_at(start);
                let spacing = sig.unit() * ppb;
                for beat in 0..sig.numerator {
                    let x = x0 + (start - origin) * ppb + beat as f32 * spacing;
                    if x < ruler.left() || x >= r.right() {
                        continue;
                    }
                    line(
                        p,
                        pos2(x, top + 11.),
                        pos2(x, top + 19.),
                        if beat == 0 { DIM } else { BORDER },
                    );
                    if x < label_end {
                        continue;
                    }
                    let value = format!("{bar}.{}", beat + 1);
                    let width = (value.len() as f32 * 6.5 + 5.).max(26.);
                    if x + width > r.right() || (spacing < width && beat != 0) {
                        continue;
                    }
                    text(
                        p,
                        pos2(x + 3., top + 8.),
                        Align2::LEFT_CENTER,
                        value,
                        10.5,
                        if beat == 0 { FG } else { DIM },
                    );
                    label_end = x + width - 1.;
                }
            }
            let hit = ui
                .interact(ruler, ui.id().with("roll ruler"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::PointingHand);
            self.ruler_input(&hit, x0, ppb, origin);
            if hit.clicked() || hit.drag_stopped() {
                let b = self.cursor_beat();
                self.ghost.roll(
                    grid_cell(&meter, origin, b, self.snap).0 - origin,
                    None,
                    drums,
                );
            }
        });
        if !drums {
            self.pitch_top = (127 - (result.state.offset.y / row).round() as i32).clamp(0, 127)
        }
        if let Some((n, v)) = audition {
            self.audition_note(n, v)
        }
    }
}
