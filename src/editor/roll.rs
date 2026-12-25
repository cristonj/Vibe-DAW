//! Piano roll and drum step grid with shared note gestures and auditioning.

use super::*;
pub(crate) mod draw;
pub(super) mod expression;
mod lane;
mod paint;
use draw::{Eraser, Pen, Sheet, tag};
use paint::grip;

/// What a drag on a note changes.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum NoteGrip {
    /// Moves it, from this pitch.
    Move(u8),
    Left,
    Right,
    /// Makes it louder or softer.
    Loud,
}
const RESIZE_WIDTH: f32 = 5.;

impl Studio {
    pub(super) fn roll(&mut self, ui: &mut Ui, drums: bool) {
        let accent = tint(self.project.tracks[self.track].tint, color(self.track));
        let length = self.selected().unwrap().length;
        self.held_wheel(ui);
        let (mut dur, mut vel) = self
            .note
            .and_then(|i| self.selected()?.notes.get(i))
            .map_or((self.length, self.velocity), |n| (n.duration, n.velocity));
        let zoom_id = ui
            .id()
            .with(("note scale", self.track, self.selected().unwrap().id.0));
        let (old, offset) = ui
            .data(|d| d.get_temp::<(f32, f32)>(zoom_id))
            .unwrap_or((1., 0.));
        let mut scale = old;
        let mut lane = lane::Lane::load(ui);
        let mut fit_notes = false;
        ui.horizontal_wrapped(|ui| {
            if ui.available_width() < 580. {
                ui.spacing_mut().item_spacing.x = 5.;
                ui.spacing_mut().button_padding.x = 7.;
            }
            // Without the captions everything still fits one line.
            let tight = !drums && ui.available_width() < 850.;
            menu::grid_menu(
                ui,
                &mut self.snap,
                "Grid · Hold Shift while dragging to ignore it",
                false,
            );
            if !drums {
                self.pens(ui);
                if !tight {
                    label(ui, "Length");
                }
                let hit = ui
                    .add(number_key(
                        DragValue::new(&mut dur)
                            .range(MIN_NOTE_BEATS..=MAX_BEATS)
                            .clamp_existing_to_range(false)
                            .max_decimals(3)
                            .speed(0.05)
                            .custom_formatter(|v, _| Snap::length_label(v))
                            .custom_parser(Snap::read_length),
                    ))
                    .named("Note length");
                hit.on_hover_text("Length of the next or selected note");
            }
            if !tight {
                label(ui, "Vel");
            }
            self.velocity_field(ui, &mut vel, accent);
            if !drums
                && ui
                    .ink_button(if lane.open { "Hide lane" } else { "Show lane" })
                    .clicked()
            {
                lane.open = !lane.open;
            }
            zoom::clip_zoom(ui, &mut scale, ZOOM_MIN);
            if !drums
                && ui
                    .ink_button("Fit notes")
                    .on_hover_text("Show every pitch in this clip")
                    .clicked()
            {
                fit_notes = true;
            }
            if !drums && !lane.open && self.note.is_some() {
                if ui.available_size_before_wrap().x > 525. {
                    expression::inspector(ui, self);
                } else {
                    ui.ink_menu_button("Note", |ui| expression::inspector(ui, self));
                }
            }
            if self.note.is_some() && ui.available_size_before_wrap().x >= 32. {
                // Selecting a note must not wrap the toolbar and move the grid under the pointer.
                let label = "Delete note";
                let width = ui
                    .painter()
                    .layout_no_wrap(label.into(), TextStyle::Button.resolve(ui.style()), FG)
                    .size()
                    .x
                    + 2. * ui.spacing().button_padding.x.ceil();
                let delete = if ui.available_size_before_wrap().x >= width.ceil() {
                    ui.ink_button(label)
                } else {
                    tool(ui, Icon::Trash, label)
                };
                if delete.clicked() {
                    self.delete_selection()
                }
            } else if self.selected().is_some_and(|c| c.notes.is_empty())
                && ui.available_size_before_wrap().x > 195.
            {
                // Once there is a note the space belongs to the controls.
                label(
                    ui,
                    if drums {
                        "Click or drag to toggle steps"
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
                let (longer, louder) = (dur - n.duration, vel - n.velocity);
                if self.note_indices().len() > 1 {
                    // Their differences stay.
                    self.shift_notes(0., 0, longer);
                    self.shift_velocities(louder);
                } else {
                    let n = &mut self.selected_mut().unwrap().notes[i];
                    n.duration = dur;
                    n.velocity = vel;
                }
            }
        } else {
            self.length = dur;
            self.velocity = vel
        }
        if !drums && lane.open {
            ui.horizontal_wrapped(|ui| {
                lane.header(ui);
                if self.note.is_some() {
                    if ui.available_width() < 510. {
                        ui.ink_menu_button("Note", |ui| expression::inspector(ui, self));
                    } else {
                        expression::inspector(ui, self);
                    }
                }
            });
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
        let fit = ((width - key) / length).max(0.01);
        let base = fit.max(if drums {
            18. / self.snap.step()
        } else {
            7. / self.snap.step()
        });
        let rail = ui.available_rect_before_wrap();
        let rail = rail
            .with_min_x(rail.left() + key)
            .with_max_x(rail.left() + width);
        let wheel = zoom::wheel(ui, rail);
        if let Some(wheel) = &wheel {
            scale *= wheel.x;
        }
        let ppb = (base * scale).clamp(fit, (base * ZOOM_MAX).max(fit));
        scale = ppb / base;
        let w = key + ppb * length;
        let reserve = if !drums && lane.open {
            lane.height.min((ui.available_height() - 68.).max(0.))
        } else {
            0.
        };
        let h = ui.available_height() - reserve - if w > width + 1. { 12. } else { 1. };
        // The height that fits this clip, until the rows get one of their own.
        let fitted = zoom_id.with("fitted");
        let mut row = if drums {
            ((h - 19.) / rows as f32).max(15.)
        } else {
            let auto = ((h - 19.) / 14.).clamp(15., 23.);
            let opened = ui.data(|d| d.get_temp::<f32>(fitted)).is_none();
            if fit_notes || opened {
                let mut pitches = self.selected().unwrap().notes.iter().map(|n| n.pitch);
                let first = pitches.next();
                let (low, high) = first.map_or((60, 60), |p| {
                    pitches.fold((p, p), |(a, b), p| (a.min(p), b.max(p)))
                });
                let whole = (h - 19.) / (f32::from(high - low) + 3.);
                ui.data_mut(|d| d.insert_temp(fitted, whole));
                if fit_notes {
                    self.panes.pitch_height = None;
                }
                if fit_notes || self.panes.pitch_height.is_none() && whole < auto {
                    self.pitch_top = (i32::from(high) + 1).min(127);
                    self.roll_focus = true;
                }
            }
            let whole = ui.data(|d| d.get_temp::<f32>(fitted)).unwrap_or(auto);
            let height = self.panes.pitch_height.unwrap_or(whole.min(auto));
            height.clamp(7., 40.)
        };
        let mut scroll = ScrollArea::both()
            .scroll_source(scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .id_salt(("roll", self.track, self.clip, drums));
        if scale != old {
            let before = base * old;
            let ratio = ppb / before;
            scroll = scroll.horizontal_scroll_offset(match &wheel {
                Some(wheel) => zoom::under(offset, wheel.at.x, ratio),
                None => zoom::anchored(
                    offset,
                    width - key,
                    (self.beat - self.selected().unwrap().start) * before,
                    ratio,
                ),
            });
        }
        let prev_row = ui.data(|d| d.get_temp::<f32>(zoom_id.with("row")));
        if let Some(wheel) = wheel.filter(|w| w.y != 1. && !drums) {
            let next = (row * wheel.y).clamp(7., 40.);
            let top = ui.data(|d| d.get_temp::<f32>(zoom_id.with("top")));
            let top = top.unwrap_or((127 - self.pitch_top) as f32 * row);
            let to = zoom::under(top, (wheel.at.y - 19.).max(0.), next / row);
            scroll = scroll.vertical_scroll_offset(to);
            self.panes.pitch_height = Some(next);
            row = next;
        } else if !drums && prev_row.is_some_and(|old| (old - row).abs() > 1e-3) {
            // Keep the visible pitches in place when the dock height changes.
            scroll = scroll.vertical_scroll_offset((127 - self.pitch_top) as f32 * row);
        }
        let origin = self.selected().unwrap().start;
        let head = self.cursor_beat() - origin;
        let follow_id = zoom_id.with("follow");
        if let Some(to) = self.follow(
            ui,
            follow_id,
            offset,
            width - key,
            w - key,
            (0.0..length).contains(&head).then_some(head * ppb),
        ) {
            scroll = scroll.horizontal_scroll_offset(to);
        }
        if self.roll_focus {
            scroll = scroll.vertical_scroll_offset(if drums {
                0.
            } else {
                (127 - self.pitch_top) as f32 * row
            });
            self.roll_focus = false;
        }
        let seen = vec2(width - key, h - 19.);
        let content = vec2(w - key, row * rows as f32);
        let from = vec2(
            offset,
            ui.data(|d| d.get_temp::<f32>(zoom_id.with("top")))
                .unwrap_or((127 - self.pitch_top) as f32 * row),
        );
        let lane_of = |pitch: u8| {
            let i = if drums {
                lanes.iter().position(|l| l.0 == pitch).unwrap_or(0)
            } else {
                usize::from(127 - pitch.min(127))
            };
            i as f32 * row
        };
        let row_of = |pitch| Rangef::new(lane_of(pitch), lane_of(pitch) + row);
        if let Some(to) = self.glide_notes(ui.ctx(), from, seen, content, ppb, row_of) {
            scroll = scroll.scroll_offset(to);
            self.let_go(ui, follow_id, to.x, width - key, w - key);
        }
        let mut audition = None;
        let mut octave = 0;
        let meter = self.transport_meter().clone();
        if reserve > 0. {
            scroll = scroll.max_height(h.max(40.)).auto_shrink([false, false]);
        }
        // Drum hits need a cell to sit in, even with the grid off.
        let grid_now = if drums {
            self.snap.stepped()
        } else {
            self.snap
        };
        let step = grid_now.step();
        let mut segments = Vec::new();
        let mut from = origin;
        for to in self
            .project
            .keys
            .iter()
            .map(|k| k.beat)
            .filter(|&b| b > origin && b < origin + length)
            .chain([origin + length])
        {
            if let Some(mask) = tools::scale(self.project.key_at(from)) {
                segments.push((from, to, mask));
            }
            from = to;
        }
        let result = scroll.show_viewport(ui, |ui, viewport| {
            let (outer, _) =
                ui.allocate_exact_size(vec2(w, row * rows as f32 + 19.), Sense::hover());
            let dot = 1. / ui.ctx().pixels_per_point();
            let snap = |v: f32| (v / dot).round() * dot;
            let r = Rect::from_min_max(outer.min + vec2(0., 19.), outer.max);
            let top = snap(outer.top() + viewport.top());
            let fixed = snap(r.left() + viewport.left());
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
            let shown_key = {
                let beat = origin + viewport.left().max(0.) / ppb;
                self.project.key_at(beat).to_owned()
            };
            let mut octaves = vec![];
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
                        Color32::from_gray(196)
                    },
                );
                let name = if drums {
                    lanes.get(i).unwrap().1.clone()
                } else {
                    pitch_name_in(n, &shown_key)
                };
                // Low rows only have room for the octaves, on a plate above the keys.
                if row < 11. && n % 12 == 0 && !drums {
                    octaves.push((k.left_center(), name.clone()));
                } else if row >= 11. || n % 12 == 0 {
                    anchored_text(
                        &keys,
                        k.left_center() + vec2(8., 0.),
                        Align::Min,
                        &name,
                        bold((row * 0.86).clamp(9., 11.5)),
                        if (dark || drums) && !hit.hovered() {
                            FG
                        } else {
                            BASE
                        },
                    );
                }
                p.rect_filled(
                    Rect::from_min_size(pos2(x0, y), vec2(w - key, row - 0.7)),
                    0.,
                    if dark {
                        BASE
                    } else {
                        RAISED.lerp_to_gamma(PANEL, 0.4)
                    },
                );
                if !drums {
                    for &(a, b, mask) in &segments {
                        if mask[n as usize % 12] {
                            p.rect_filled(
                                Rect::from_min_size(
                                    pos2(x0 + (a - origin) * ppb, y),
                                    vec2((b - a) * ppb, row - 0.7),
                                ),
                                0.,
                                ACCENT.gamma_multiply(0.12),
                            );
                        }
                    }
                }
            }
            for (at, name) in octaves {
                let plate = Rect::from_center_size(at + vec2(16., 0.), vec2(28., 12.));
                keys.rect_filled(plate, 2., Color32::from_gray(214));
                centered_text(&keys, plate.center(), &name, bold(9.5), BASE);
            }
            let left = origin + ((p.clip_rect().left() - x0) / ppb).max(0.);
            let right = origin + ((p.clip_rect().right() - x0) / ppb).min(length);
            let bars = meter.bar_at(left)..=meter.bar_before(right);
            for bar in bars.clone() {
                let start = meter.bar_start(bar);
                let from = start.max(origin);
                let end = meter.bar_end(bar).min(origin + length);
                let unit = meter.signature_at(start).unit();
                let step = if drums {
                    step
                } else {
                    grid_now.drawn(&meter, start, ppb)
                };
                // Rounding in thirds must not add a line just before the bar.
                let first = ((left - from) / step).max(0.) as u32;
                let last = ((right.min(end) - from) / step - 1e-3).ceil().max(0.) as u32;
                for n in first..last {
                    let q = from + n as f32 * step;
                    let x = x0 + ppb * (q - origin);
                    if drums {
                        let size = ppb * step.min(end - q);
                        let shade = if ((q - start) / unit + 1e-3) as u32 % 2 == 1 {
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
                        } else if ((q - start) / unit - ((q - start) / unit).round()).abs() < 1e-3 {
                            BORDER
                        } else {
                            RAISED
                        };
                        line(&p, pos2(x, r.top()), pos2(x, r.bottom()), shade);
                    }
                }
            }
            let picks = ui.input(|i| {
                let m = i.modifiers;
                m.ctrl || m.command || m.shift
            });
            let spot = |p: Pos2| vec2((p.x - x0) / ppb, (p.y - r.top()) / row);
            let (at, press, pressed) = ui.input(|i| {
                let p = &i.pointer;
                (p.interact_pos(), p.press_origin(), p.primary_pressed())
            });
            // Kept as a place in the clip, because the view can scroll under a
            // held note.
            let held_at = response.id.with("held at");
            if pressed && let Some(p) = press {
                ui.data_mut(|d| d.insert_temp(held_at, spot(p)));
            }
            let pulled = ui
                .data(|d| d.get_temp::<Vec2>(held_at))
                .zip(at)
                .map_or(Vec2::ZERO, |(from, to)| (spot(to) - from) * vec2(ppb, row));
            let sheet = Sheet {
                grid: grid_now.unless_shift(ui.ctx()),
                meter: &meter,
                origin,
                length,
                scale: vec2(ppb, row),
            };
            // The pen writes as soon as the button goes down.
            if pressed
                && !drums
                && !picks
                && matches!(self.pen, Pen::Draw | Pen::Paint)
                && response.is_pointer_button_down_on()
                && let Some(p) = press
            {
                self.begin_sketch(spot(p), &sheet);
            }
            let over = ui.rect_contains_pointer(p.clip_rect().intersect(grid));
            self.eraser = self.arm_eraser(ui, over, !drums && !picks, &spot);
            let preview = tools_ui::preview(ui.ctx());
            let c = preview
                .as_ref()
                .and_then(|p| p.tracks.get(self.track)?.clips.get(self.clip?))
                .unwrap_or_else(|| self.selected().unwrap());
            let mut bend = None;
            let index = expression::Index::get(ui, c);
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
            let mut stroke = self.drum_stroke;
            let begun = response.drag_started_by(PointerButton::Primary);
            if begun && !picks && drums {
                stroke = press.map(|p| (true, p));
            }
            if drums && let (Some(Eraser::At(_)), None) = (self.eraser, stroke) {
                stroke = press.map(|p| (false, p));
            }
            let erasing = matches!(self.eraser, Some(Eraser::At(_)));
            let band = if self.sketch.is_some() || stroke.is_some() || erasing {
                None
            } else {
                selection::marquee(&response, &p)
            };
            if band.is_some() {
                ids = selection::band_base(&response, &ids);
                selected = ids.first().copied();
            }
            let mut command = None;
            let mut tip = String::new();
            let (mut copy, mut louder) = (false, 0.);
            let mut drag = self.note_drag;
            let mut lane_for = [-1_i32; 128];
            for (i, (pitch, _)) in lanes.iter().enumerate() {
                lane_for[*pitch as usize] = i as i32;
            }
            let visible = p.clip_rect();
            let start_beat = (visible.left() - x0 - 4.) / ppb;
            let end_beat = (visible.right() - x0) / ppb;
            let multi = self.clips_selected.len() > 1;
            if !drums && (multi || tools_ui::ghost_notes(ui.ctx())) {
                for (index, track) in preview
                    .as_ref()
                    .unwrap_or(&self.project)
                    .tracks
                    .iter()
                    .enumerate()
                {
                    if (!multi && (index == self.track || track.sound == Sound::Drums))
                        || track.sound == Sound::Audio
                    {
                        continue;
                    }
                    for (j, other) in track.clips.iter().enumerate() {
                        if multi
                            && (!self.clips_selected.contains(&(index, j))
                                || (index == self.track && Some(j) == self.clip))
                        {
                            continue;
                        }
                        let offset = if multi { origin - other.start } else { 0. };
                        if other.end() + offset <= left
                            || other.start + offset >= right
                            || (!multi && other.muted)
                        {
                            continue;
                        }
                        for note in &other.notes {
                            let start = other.start + offset + note.start;
                            let end = (start + note.duration).min(other.end() + offset).min(right);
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
            self.compare_notes(&p, pos2(x0, r.top()), ppb, row, drums.then_some(&lane_for));
            self.ghost.notes(
                &self.project,
                &p,
                grid,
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
                drums.then_some(step),
            );
            for (g, level) in self.glow.gone().filter(|(g, _)| g.clip == Some(c.id.0)) {
                let lane = if drums {
                    lane_for[g.pitch as usize]
                } else {
                    127 - g.pitch as i32
                };
                if (0..rows as i32).contains(&lane) {
                    let rect = Rect::from_min_size(
                        pos2(x0 + g.start * ppb, r.top() + row * lane as f32 + 2.),
                        vec2((g.length * ppb).max(3.), row - 4.),
                    );
                    ghost(&p, rect, 0., level);
                }
            }
            let range = if drag.is_some() {
                0..c.notes.len()
            } else {
                index.visible(start_beat, end_beat, step)
            };
            for i in range {
                let n = &c.notes[i];
                let dragged = selected == Some(i) && drag.is_some();
                let duration = if drums { step } else { n.duration };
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
                    step.min(meter.bar_end(meter.bar_at(origin + n.start)) - (origin + n.start))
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
                if !drums
                    && hit
                        .hover_pos()
                        .is_some_and(|p| grip(rect, p, n.pitch) != NoteGrip::Move(n.pitch))
                {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                }
                if band.is_some_and(|b| b.intersects(rect)) {
                    ids.insert(i);
                    selected.get_or_insert(i);
                }
                let picked = ids.contains(&i);
                let own = note_menu::note_color(n.color, accent);
                // A picked note keeps its color and its name. The outline marks it.
                let col = if picked {
                    own.lerp_to_gamma(FG, 0.45)
                } else if hit.hovered() {
                    own.lerp_to_gamma(FG, 0.25)
                } else {
                    shade(own, 0.6 + n.velocity * 0.4)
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
                if picked {
                    // Inside the note, so the ruler never cuts the top row's.
                    p.rect_stroke(rect, 0., Stroke::new(1.5_f32, ACCENT), StrokeKind::Inside);
                }
                light(&p, rect, 0., self.glow.level(Mark::note(c, n)));
                self.guide.spot(
                    guide::Spot::Note(c.id.0, n.pitch, n.start.to_bits()),
                    rect,
                    p.clip_rect(),
                );
                let handles = ids.contains(&i) && ids.len() == 1 && !erasing;
                if !drums
                    && n.expression.bend_from == 0.
                    && n.expression.bend_to == 0.
                    && n.expression.articulation != Articulation::Slide
                    && rect.width() > 28.
                    && row > 10.
                {
                    text(
                        &p,
                        if handles {
                            // Between the two grips.
                            rect.center()
                        } else {
                            rect.left_center() + vec2(4., 0.)
                        },
                        if handles {
                            Align2::CENTER_CENTER
                        } else {
                            Align2::LEFT_CENTER
                        },
                        pitch_name_in(n.pitch, self.project.key_at(origin + n.start)),
                        10.,
                        readable_on(col),
                    )
                }
                if !drums
                    && let Some(expr) =
                        expression::paint(ui, &p, rect, n, handles, hit.id, &index.slides)
                {
                    bend = Some((i, expr));
                    continue;
                }
                if erasing || self.sketch.is_some() {
                    continue;
                }
                let m = ui.input(|i| i.modifiers);
                if self.right_erases && !(m.ctrl || m.command) {
                    if hit.secondary_clicked() {
                        remove = Some(i);
                        continue;
                    }
                } else {
                    note_menu::show(&hit, Some(n), &mut command, self);
                }
                if drums
                    && !picks
                    && !ids.contains(&i)
                    && hit.drag_started_by(PointerButton::Primary)
                {
                    // Selected hits move. Any other hit starts a stroke that clears.
                    let press = ui.input(|i| i.pointer.press_origin());
                    stroke = press.map(|p| (false, p));
                } else if drums && hit.clicked() && !(m.ctrl || m.command || m.shift) {
                    ids.clear();
                    remove = Some(i)
                } else if selection::starts_selection(&hit) {
                    selected = selection::pick_note(&mut ids, i, selected, &hit, &c.notes);
                    if hit.secondary_clicked() {
                        continue;
                    }
                    audition = Some((n.pitch, n.velocity));
                    let press = ui.input(|i| i.pointer.press_origin()).filter(|_| !drums);
                    let held = press.map_or(NoteGrip::Move(n.pitch), |a| grip(rect, a, n.pitch));
                    // Ctrl only picks, even when the hand slips.
                    let ctrl = m.ctrl || m.command;
                    let held = if ctrl && m.shift && !drums {
                        NoteGrip::Loud
                    } else {
                        held
                    };
                    drag = (!ctrl || held == NoteGrip::Loud).then_some((n.start, n.duration, held));
                    // The ones that stay behind are the copies. Resizing makes none.
                    copy = m.alt
                        && matches!(drag, Some((_, _, NoteGrip::Move(_))))
                        && hit.drag_started_by(PointerButton::Primary);
                }
                if hit.dragged_by(PointerButton::Primary)
                    && let Some((start, duration, grip)) = drag
                {
                    let d = pulled;
                    let mut new = *n;
                    // A pitch-only gesture must preserve human timing, even
                    // for a pickup or a note closer to the end than one step.
                    let grid_now = grid_now.unless_shift(ui.ctx());
                    let nudge = grid_now.nudge(&meter, origin + start);
                    let vertical = d.x.abs() < (nudge * ppb * 0.5).clamp(3., 6.);
                    match grip {
                        NoteGrip::Loud => {
                            louder = -ui.input(|i| i.pointer.delta().y) / 160.;
                        }
                        NoteGrip::Right => {
                            new.duration = if vertical {
                                duration
                            } else {
                                let q = origin + n.start;
                                let next = grid_now.cell(&meter, origin, q).1;
                                let end = grid_now.snap(&meter, origin, q + duration + d.x / ppb);
                                (end.max(next) - q)
                                    .min(length - n.start)
                                    .max(MIN_NOTE_BEATS)
                            };
                        }
                        NoteGrip::Left => {
                            let end = start + duration;
                            new.start = if vertical {
                                start
                            } else {
                                let at = origin + start + d.x / ppb;
                                let last = grid_now.cell(&meter, origin, origin + end - 1e-3).0;
                                let to = grid_now.snap(&meter, origin, at).min(last) - origin;
                                to.max(0.).min(end - MIN_NOTE_BEATS)
                            };
                            new.duration = end - new.start;
                        }
                        NoteGrip::Move(pitch) => {
                            new.start = if vertical {
                                start
                            } else {
                                (grid_now.snap(&meter, origin, origin + start + d.x / ppb) - origin)
                                    .clamp(0., (length - nudge.min(duration)).max(0.))
                            };
                            if !drums {
                                new.pitch =
                                    (pitch as i32 - (d.y / row).round() as i32).clamp(0, 127) as u8;
                                let key = SongKey::parse(self.project.key_at(origin + new.start));
                                if self.in_key
                                    && new.pitch != pitch
                                    && let Some(key) = key
                                {
                                    new.pitch = draw::into_key(new.pitch, &key.mask());
                                }
                            }
                        }
                    }
                    if n.pitch != new.pitch {
                        audition = Some((new.pitch, new.velocity))
                    }
                    let key = self.project.key_at(origin + new.start);
                    tip = match grip {
                        NoteGrip::Move(_) => pitch_name_in(new.pitch, key),
                        NoteGrip::Loud => format!("Vel {:.0}%", n.velocity * 100.),
                        _ => Snap::length_label(new.duration.into()),
                    };
                    // Loudness is changed for the whole selection below.
                    if grip != NoteGrip::Loud {
                        edit = Some((i, new));
                    }
                }
            }
            self.drum_stroke = stroke;
            self.note_drag = drag;
            if response.clicked() || band.is_some() || selected.is_some() {
                self.release_track();
            }
            if self.sketch.is_none() {
                self.note = selected;
                self.notes_selected = ids;
            }
            if copy {
                let ids = self.note_indices();
                let c = self.selected_mut().unwrap();
                let copies: Vec<_> = ids.iter().map(|&i| c.notes[i]).collect();
                c.notes.extend(copies);
            }
            if louder != 0. {
                self.shift_velocities(louder);
            }
            let cell_at = |x: f32| grid_now.cell(&meter, origin, origin + (x - x0) / ppb);
            note_menu::show(&response, None, &mut command, self);
            if let Some((i, e)) = bend {
                self.selected_mut().unwrap().notes[i].expression = e;
            } else if let Some(cmd) = command {
                let pos = response
                    .ctx
                    .data(|d| d.get_temp::<Pos2>(response.id.with("here")))
                    .unwrap_or(grid.min);
                let beat = cell_at(pos.x).0 - origin;
                let pitch = pitch_at((((pos.y - r.top()) / row) as usize).min(rows - 1));
                self.note_command(cmd, &response.ctx, beat, pitch, &mut audition);
            } else if self.sketch.is_some() {
                let down = ui.input(|i| i.pointer.primary_down());
                tip = self.sketch(at.map(spot).filter(|_| down), &sheet, ui.ctx());
                if !down {
                    self.sketch = None;
                }
            } else if !drums && let (Some(Eraser::At(last)), Some(now)) = (self.eraser, at) {
                self.erase(last, spot(now), sheet.scale);
                self.eraser = Some(Eraser::At(spot(now)));
            } else if let Some((on, last)) = self.drum_stroke {
                let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or(last);
                let pos = pos.clamp(grid.min, grid.max - Vec2::splat(0.5));
                let mut steps = vec![];
                let size = vec2(step * ppb, row) / 2.;
                let count = ((pos - last) / size).abs().max_elem().ceil().max(1.) as usize;
                for k in 0..=count {
                    let at = last.lerp(pos, k as f32 / count as f32);
                    let lane = (((at.y - r.top()) / row).max(0.) as usize).min(rows - 1);
                    let (left, right) = cell_at(at.x);
                    steps.push((pitch_at(lane), left - origin..(right - origin).min(length)));
                }
                self.drum_stroke = Some((on, pos));
                if let Some(pitch) = self.paint_hits(steps, on) {
                    let at = cell_at(pos.x).0 - origin;
                    self.ghost.roll(at, on.then_some(pitch), true);
                    if on {
                        audition = Some((pitch, self.velocity));
                    }
                }
            } else if let Some(i) = remove {
                let removed = self.selected_mut().unwrap().notes.remove(i);
                // Never offer a removed hit again. Look at the bars after it.
                let bar = meter.bar_at(origin + removed.start);
                self.ghost
                    .roll((meter.bar_end(bar) - origin).min(length), None, drums);
                self.note = None;
                self.notes_selected.clear();
            } else if let Some((i, n)) = edit {
                let old = self.selected().unwrap().notes[i];
                let left = self.note_drag.is_some_and(|d| d.2 == NoteGrip::Left);
                if self.notes_selected.len() > 1 && left {
                    self.trim_starts(n.start - old.start);
                } else if self.notes_selected.len() > 1 {
                    self.shift_notes(n.start - old.start, 0, n.duration - old.duration);
                    self.move_pitch(old.pitch, n.pitch);
                } else {
                    self.selected_mut().unwrap().notes[i] = n
                }
                self.ghost.roll(n.start, Some(n.pitch), drums);
            } else if response.clicked()
                && (drums || self.pen != Pen::Erase)
                && let Some(pos) = response.interact_pointer_pos()
            {
                let (left, right) = cell_at(pos.x);
                let b = left - origin;
                let lane = ((pos.y - r.top()) / row) as usize;
                if lane < rows && b >= 0. && b < length {
                    if drums {
                        let (n, vel) = (pitch_at(lane), self.velocity);
                        self.notes_selected.clear();
                        let c = self.selected_mut().unwrap();
                        c.add(
                            n,
                            b,
                            (right - left).min(length - b).max(MIN_NOTE_BEATS),
                            vel,
                        );
                        self.note = None;
                        self.ghost.roll(b, Some(n), drums);
                        audition = Some((n, vel))
                    } else {
                        self.write_note(lane as i32, b, length);
                    }
                }
            } else if !drums && over && response.hovered() && !ui.input(|i| i.pointer.any_down()) {
                self.preview_note(&p, at.map(spot), &sheet, pos2(x0, r.top()), picks);
            }
            self.pull_view(ui, at, press);
            if head >= 0. && head < length {
                playhead(&p, x0 + head * ppb, r.top(), r.bottom())
            }
            let p = ui.painter();
            p.rect_filled(
                Rect::from_min_max(ruler.min - vec2(key, 0.), ruler.max),
                0.,
                PANEL,
            );
            if !drums {
                let corner = Rect::from_min_size(pos2(fixed, top), vec2(key - 2., 19.));
                octave = self.octave_buttons(ui, corner);
            }
            let p = ui.painter();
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
            self.ruler_input(&hit, x0, ppb, origin, self.snap);
            if let Some(at) = at {
                let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(grid));
                tag(&p, at, &tip);
            }
        });
        self.follow_settled(ui, follow_id, result.state.offset.x);
        ui.data_mut(|d| {
            d.insert_temp(zoom_id, (scale, result.state.offset.x));
            d.insert_temp(zoom_id.with("top"), result.state.offset.y);
            d.insert_temp(zoom_id.with("row"), row);
        });
        if !drums {
            if reserve > 12. {
                lane.draw(
                    ui,
                    self,
                    result.inner_rect.left() + key - result.state.offset.x,
                    ppb,
                    key,
                    reserve,
                );
            }
            lane.save(ui);
            self.pitch_top = (127 - (result.state.offset.y / row).round() as i32).clamp(0, 127);
            if octave != 0 {
                self.pitch_top = (self.pitch_top + octave).clamp(8, 127);
                self.roll_focus = true;
            }
        }
        if let Some((n, v)) = audition {
            self.audition_note(n, v)
        }
        // The next note takes after the one that was just chosen or changed.
        if !drums
            && self.notes_selected.len() <= 1
            && !ui.input(|i| i.pointer.any_down())
            && let Some(n) = self
                .note
                .and_then(|i| self.selected()?.notes.get(i).copied())
        {
            self.length = n.duration;
            self.velocity = n.velocity;
        }
    }
}
