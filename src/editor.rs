use crate::skin::*;
use crate::{model::*, studio::*};
use eframe::egui::*;

pub(crate) mod context;
mod cues;
mod note_menu;
mod selection;
#[cfg(test)]
mod tests;
pub(crate) mod tools;
mod tools_ui;
fn on_edge(r: Rect, p: Pos2, width: f32) -> bool {
    p.x > r.right() - width.min(r.width() / 3.)
}
// Reset the edit grid at each downbeat. In a 7/8 bar, for example, a
// quarter-note grid has three full cells and a final eighth-note cell.
fn grid_cell(meter: &MeterMap, origin: f32, quarter: f32, step: f32) -> (f32, f32) {
    let q = quarter.clamp(origin, MAX_BEATS);
    let bar = meter.bar_at(q);
    let start = meter.bar_start(bar).max(origin);
    let left = start + ((q - start) / step).floor() * step;
    (left, (left + step).min(meter.bar_end(bar)))
}

pub(crate) fn snap_at(meter: &MeterMap, origin: f32, quarter: f32, step: f32) -> f32 {
    let (a, b) = grid_cell(meter, origin, quarter, step);
    if quarter - a < b - quarter { a } else { b }
}

pub(crate) fn timeline_grid(p: &Painter, meter: &MeterMap, r: Rect, ppb: f32, label_y: f32) {
    let x0 = r.left();
    let first = meter.bar_at((p.clip_rect().left() - x0) / ppb);
    let last = meter.bar_before((p.clip_rect().right().min(r.right()) - x0) / ppb);
    let mut label_end = p.clip_rect().left() - 1.;
    for bar in first..=last {
        let start = meter.bar_start(bar);
        let sig = meter.signature_at(start);
        let x = x0 + start * ppb;
        let change = (bar > 1 || sig != Signature::new(4, 4))
            && meter
                .changes()
                .binary_search_by_key(&bar, |m| m.bar)
                .is_ok();
        if x >= label_end {
            let name = if change && sig.length() * ppb >= 43. {
                format!("{bar}  {sig}")
            } else {
                bar.to_string()
            };
            label_end = x + 11. + name.len() as f32 * 6.5;
            text(
                p,
                pos2(x + 6., label_y),
                Align2::LEFT_CENTER,
                name,
                11.,
                if change { MINT } else { DIM },
            );
        }
        for i in 0..sig.numerator {
            let x = x + i as f32 * sig.unit() * ppb;
            let color = if i == 0 {
                if change {
                    MINT.gamma_multiply(0.5)
                } else {
                    BORDER
                }
            } else if sig.unit() * ppb >= 4. {
                Color32::from_rgb(25, 30, 44)
            } else {
                break;
            };
            line(p, pos2(x, r.top()), pos2(x, r.bottom()), color);
        }
    }
}

fn pattern(meter: &MeterMap, quarter: f32) -> Clip {
    let bar = meter.bar_at(quarter).min(meter.bar_before(MAX_BEATS));
    let start = meter.bar_start(bar);
    Clip::new("Pattern", start, meter.bar_end(bar) - start)
}

fn shade(accent: Color32, strength: f32) -> Color32 {
    BASE.lerp_to_gamma(accent, strength)
}
fn inspector(
    ui: &mut Ui,
    name: &str,
    x: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f32,
) {
    ui.horizontal(|ui| {
        ui.set_width(180.);
        label(ui, name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(DragValue::new(x).range(range).speed(speed).max_decimals(3));
        });
    });
}
fn draw_clip(
    p: &Painter,
    r: Rect,
    c: &Clip,
    project: &Project,
    col: Color32,
    selected: bool,
    muted: bool,
) {
    if !p.clip_rect().intersects(r) {
        return;
    }
    let col = if muted { DIM } else { col };
    let strength = if muted {
        0.10
    } else if selected {
        0.50
    } else {
        0.30
    };
    let outline = if selected { ACCENT } else { shade(col, 0.5) };
    let radius = CornerRadius {
        nw: 4,
        ne: 4,
        sw: 2,
        se: 2,
    };
    p.rect_filled(r, radius, shade(col, strength));
    p.rect_stroke(
        r,
        radius,
        Stroke::new(if selected { 1.8_f32 } else { 1.0_f32 }, outline),
        StrokeKind::Inside,
    );
    if r.width() < 8. {
        return;
    }
    let p = &p.with_clip_rect(p.clip_rect().intersect(r));
    let height = if r.height() < 47. { 15. } else { 18. };
    let head = Rect::from_min_size(r.min, vec2(r.width(), height));
    p.rect_filled(
        head,
        CornerRadius {
            nw: 4,
            ne: 4,
            sw: 0,
            se: 0,
        },
        col,
    );
    let label = p.layout_no_wrap(c.name.clone(), bold(11.8), BASE);
    p.galley(
        ink_origin(&label, head.left_center() + vec2(6., 0.), Align::Min),
        label,
        BASE,
    );
    let area = Rect::from_min_max(r.min + vec2(3., height + 3.), r.max - vec2(3., 4.));
    let col = col.lerp_to_gamma(FG, if selected { 0.65 } else { 0.32 });
    if let Some(s) = c.sample.and_then(|i| project.samples.get(i)) {
        let recording = crate::audio::Recording::new(s.clone(), c);
        let pixels = area.width().ceil() as usize;
        let first = (p.clip_rect().left() - area.left()).max(0.) as usize;
        let last = ((p.clip_rect().right() - area.left()).ceil() as usize).min(pixels);
        let duration = c.length as f64 * 60. / project.bpm as f64;
        for i in first..last {
            let step = duration / pixels as f64;
            let peak = recording
                .peak(i as f64 * step, (i + 1) as f64 * step, duration)
                .min(1.);
            let x = area.left() + i as f32 * area.width() / pixels as f32;
            let amp = area.height() * 0.5 * peak;
            line(
                p,
                pos2(x, area.center().y - amp),
                pos2(x, area.center().y + amp),
                col,
            )
        }
    } else {
        let lo = c.notes.iter().map(|n| n.pitch).min().unwrap_or(0);
        let hi = c.notes.iter().map(|n| n.pitch).max().unwrap_or(127);
        let step = area.width() / c.length;
        let start = (p.clip_rect().left() - area.left() - 2.) / step;
        let end = (p.clip_rect().right() - area.left()) / step;
        for n in &c.notes {
            if n.start > end || n.start + n.duration < start {
                continue;
            }
            let x = area.left() + step * n.start;
            let y = area.top()
                + (area.height() - 2.)
                    * if hi == lo {
                        0.5
                    } else {
                        (hi - n.pitch) as f32 / (hi - lo) as f32
                    };
            p.rect_filled(
                Rect::from_min_size(
                    pos2(x, y),
                    vec2((n.duration * area.width() / c.length - 1.).max(2.), 2.1),
                ),
                1.,
                col,
            );
        }
    }
}
impl Studio {
    /// A ruler drag is a single transport operation. Track the proposed beat
    /// visually, leaving the running renderer alone until the pointer is released.
    /// Re-seeking at UI refresh rate loops a few milliseconds of the same attack.
    fn ruler_input(&mut self, hit: &Response, x0: f32, ppb: f32, start: f32) {
        let position = || {
            hit.interact_pointer_pos().map(|p| {
                snap_at(
                    self.transport_meter(),
                    start,
                    start + (p.x - x0) / ppb,
                    self.snap,
                )
            })
        };
        if hit.clicked() {
            if let Some(beat) = position() {
                self.seek(beat);
            }
        } else if hit.drag_started()
            || (self.scrubbing.is_some() && (hit.dragged() || hit.drag_stopped()))
        {
            self.scrubbing = position().or(self.scrubbing);
        }
    }
    fn add_track(&mut self, sound: Sound) {
        if self.project.tracks.len() >= MAX_TRACKS {
            self.status = format!("This project has reached the {MAX_TRACKS}-track limit.");
            return;
        }
        let mut t = Track::new(sound.name(), sound);
        t.clips.push(pattern(&self.project.meter, self.beat));
        self.project.tracks.push(t);
        self.select(self.project.tracks.len() - 1, Some(0));
        self.ghost.arrange(self.beat, Some(self.track), false);
        self.dock = Dock::Editor;
    }
    pub fn duplicate(&mut self) {
        if matches!(self.dock, Dock::Cues | Dock::Automation) {
            return;
        }
        if self.clips_selected.len() > 1 {
            self.duplicate_clips();
            return;
        }
        let Some(mut c) = self.selected().cloned() else {
            return;
        };
        c.id = crate::model::ObjectId::new();
        c.start = c.end();
        let t = &mut self.project.tracks[self.track];
        if !t.fits(c.start, c.length, None) {
            self.status = if c.end() > MAX_BEATS {
                "Cannot duplicate past the end of the timeline".into()
            } else {
                format!(
                    "Cannot duplicate · bars {}–{} are occupied",
                    self.project.meter.bar_at(c.start),
                    self.project.meter.bar_before(c.end())
                )
            };
            return;
        }
        t.clips.push(c);
        let id = t.clips.len() - 1;
        self.select(self.track, Some(id));
        self.status = shortcut!("Duplicated clip · ", "D").into()
    }
    pub fn delete_selection(&mut self) {
        if self.dock == Dock::Automation {
            self.delete_automation_point();
            return;
        }
        if self.dock == Dock::Cues {
            if self.selected_cue < self.project.cues.len() {
                self.project.cues.remove(self.selected_cue);
            }
            return;
        }
        if self.dock == Dock::Mixer {
            return;
        }
        if self.note.is_some() {
            let ids = self.note_indices();
            if let Some(c) = self.selected_mut() {
                for i in ids.into_iter().rev() {
                    c.notes.remove(i);
                }
            }
            self.note = None;
            self.notes_selected.clear();
            return;
        }
        if self.clips_selected.len() > 1 {
            for (i, j) in std::mem::take(&mut self.clips_selected).into_iter().rev() {
                self.project.tracks[i].clips.remove(j);
            }
            self.clip = None;
            return;
        }
        self.clips_selected.clear();
        if let Some(i) = self.clip.take()
            && let Some(t) = self.project.tracks.get_mut(self.track)
            && i < t.clips.len()
        {
            t.clips.remove(i);
        }
    }
    // Both editors use the same horizontal clock, so a node stays directly
    // below its clip through zoom, meter changes and scrolling.
    pub(crate) fn arrangement_scale(&self, width: f32) -> (f32, f32, f32) {
        let left = self.panes.headers(width);
        let visible = self.producer.preview().unwrap_or(&self.project);
        let meter = self.transport_meter();
        let end = visible
            .tracks
            .iter()
            .map(|t| t.automation.end())
            .fold(visible.beats().max(self.project.loop_end), f32::max);
        let last = meter
            .bar_before(end)
            .max(meter.changes().last().map_or(1, |m| m.bar))
            .max(8);
        let quarters = meter.bar_end(last);
        let ppb = ((width - left) / quarters).max(12.) * self.zoom;
        (left, ppb, (left + quarters * ppb).max(width))
    }
    pub fn arrangement(&mut self, ui: &mut Ui) {
        let mut menu = context::Menus::default();
        let meter = self.project.meter.clone();
        ui.horizontal(|ui| {
            let mut first = meter.bar_at(self.project.loop_start);
            let mut last = meter.bar_before(self.project.loop_end);
            let bars = format!("Bars {first} – {last}");
            let zoom = format!("{:.0}%", self.zoom * 100.);
            let width = ui.available_width();
            if width < 540. {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.spacing_mut().button_padding.x = 7.;
            }
            // Reserve all eight controls before adding labels. The time range
            // can grow by several digits and the Producer can resize independently.
            let text_width = |s: &str, size| {
                ui.painter()
                    .layout_no_wrap(s.into(), bold(size), FG)
                    .size()
                    .x
            };
            let gap = ui.spacing().item_spacing.x;
            let button_width = |s: &str| text_width(s, 13.) + 2. * ui.spacing().button_padding.x;
            let mut spare = width - (6. * 30. + 76. + button_width(&zoom) + 7. * gap + 9.);
            let mut fits = |extra: f32| {
                if spare < extra {
                    return false;
                }
                spare -= extra;
                true
            };
            let show_range = fits(button_width(&bars) - 30.);
            let show_add = fits(button_width("+  Add track") - 30.);
            let show_import = fits(text_width("Import", 13.) + 42. - 30.);
            let show_heading = fits(text_width("Arrangement", 16.) + gap + 7.);
            let hidden = self.panes.tracks_hidden;
            let hint = if hidden {
                "Show track headers"
            } else {
                "Hide track headers"
            };
            if tool(ui, Icon::Tracks, hint).clicked() {
                self.panes.tracks_hidden = !hidden;
                toggle_sound(ui.ctx(), hidden);
                ui.ctx().request_repaint();
            }
            if show_heading {
                ui.label(title("Arrangement", 16.));
                ui.add_space(7.);
            }
            ui.add_enabled_ui(self.project.tracks.len() < MAX_TRACKS, |ui| {
                let add = if show_add {
                    ui.ink_button("+  Add track")
                } else {
                    control(ui, Icon::Plus, "", "Add track", RAISED, FG)
                };
                Popup::menu(&add).show(|ui| {
                    for sound in Sound::SYNTHS {
                        if ui.ink_button(sound.name()).clicked() {
                            self.add_track(sound);
                            ui.close()
                        }
                    }
                    if ui.ink_button("Import recording…").clicked() {
                        self.queue(Action::Import);
                        ui.close()
                    }
                });
            })
            .response
            .on_disabled_hover_text(format!("Maximum {MAX_TRACKS} tracks per project"));
            if control(
                ui,
                Icon::Import,
                if show_import { "Import" } else { "" },
                shortcut!("Import audio or MIDI  ·  ", "I"),
                Color32::TRANSPARENT,
                DIM,
            )
            .clicked()
            {
                self.queue(Action::Import)
            }
            aligned_field(ui, &mut self.project.key, 62., 16, Align::Center)
                .on_hover_text("Song key");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Plus, "Zoom in").clicked() {
                    self.zoom = (self.zoom * 1.4).min(10.)
                }
                if ui
                    .ink_small_button(zoom)
                    .on_hover_text("Reset zoom")
                    .clicked()
                {
                    self.zoom = 1.
                }
                if tool(ui, Icon::Minus, "Zoom out").clicked() {
                    self.zoom = (self.zoom / 1.4).max(0.5)
                }
                let range = if show_range {
                    ui.ink_button(bars)
                } else {
                    tool(ui, Icon::Loop, &format!("{bars} · Loop and swing"))
                };
                Popup::menu(&range).show(|ui| {
                    ui.add(switch(&mut self.project.repeat, "Loop playback", MINT));
                    ui.horizontal(|ui| {
                        label(ui, "Bars");
                        let mut change =
                            ui.add(DragValue::new(&mut first).range(1..=last)).changed();
                        label(ui, "to");
                        change |= ui
                            .add(
                                DragValue::new(&mut last)
                                    .range(first..=meter.bar_before(MAX_BEATS)),
                            )
                            .changed();
                        if change {
                            self.project.loop_start = meter.bar_start(first);
                            self.project.loop_end = meter.bar_end(last);
                        }
                    });
                    if ui.ink_button("Fit whole song").clicked() {
                        self.project.loop_start = 0.;
                        self.project.loop_end =
                            meter.bar_end(meter.bar_before(self.project.beats()));
                        ui.close()
                    }
                    let mut swing = self.project.swing * 100.;
                    inspector(ui, "Swing %", &mut swing, 0.0..=100., 0.3);
                    if (swing / 100. - self.project.swing).abs() > 0.0001 {
                        self.project.swing = swing / 100.
                    }
                });
            });
        });
        let width = ui.available_width() - 10.;
        let height = ui.available_height() - 4.;
        let (left, ppb, w) = self.arrangement_scale(width);
        let visible = self.producer.preview().unwrap_or(&self.project);
        let cue_h = if visible.cues.is_empty() { 0. } else { 24. };
        let row = ((height - 32. - cue_h) / visible.tracks.len().max(5) as f32).clamp(42., 88.);
        let h = height.max(32. + cue_h + row * visible.tracks.len() as f32);
        let scroll = ScrollArea::both()
            .id_salt("lanes")
            .horizontal_scroll_offset(self.lane.offset)
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let x0 = r.left() + left;
                let y0 = r.top() + 31. + cue_h;
                let pinned = r.min + viewport.min.to_vec2();
                let lane_top = pinned.y + 31. + cue_h;
                let header = ui.painter().clone();
                let view = Rect::from_min_max(pos2(pinned.x + left, r.top()), r.max);
                let p = header.with_clip_rect(header.clip_rect().intersect(view));
                let ruler =
                    Rect::from_min_max(pos2(x0, pinned.y + cue_h), pos2(r.right(), lane_top));
                header.rect_filled(r, 0., PANEL);
                p.rect_filled(
                    Rect::from_min_max(pos2(x0, lane_top), r.max),
                    0.,
                    Color32::from_rgb(8, 10, 18),
                );
                if !self.panes.tracks_hidden {
                    text(
                        &header,
                        pinned + vec2(13., 16. + cue_h),
                        Align2::LEFT_CENTER,
                        format!(
                            "{}  {}",
                            self.project.tracks.len(),
                            if self.project.tracks.len() == 1 {
                                "TRACK"
                            } else {
                                "TRACKS"
                            }
                        ),
                        11.,
                        DIM,
                    );
                }
                if cue_h > 0. {
                    if !self.panes.tracks_hidden {
                        icon(&header, pinned + vec2(21., 13.), Icon::Pen, DIM);
                        text(
                            &header,
                            pinned + vec2(36., 12.),
                            Align2::LEFT_CENTER,
                            "Notes & lyrics",
                            12.,
                            DIM,
                        );
                    }
                    let strip = Rect::from_min_max(pos2(x0, pinned.y), ruler.right_top());
                    let lane = ui.interact(
                        strip.intersect(view),
                        ui.id().with("cue lane"),
                        Sense::click(),
                    );
                    menu.ruler(&lane, self, x0, ppb, None);
                    let mut cues: Vec<_> = self
                        .producer
                        .preview()
                        .unwrap_or(&self.project)
                        .cues
                        .iter()
                        .enumerate()
                        .collect();
                    cues.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
                    for (k, &(index, c)) in cues.iter().enumerate() {
                        let x = x0 + c.start * ppb;
                        let end = cues.get(k + 1).map_or(r.right(), |v| x0 + v.1.start * ppb);
                        let cue = Rect::from_min_size(
                            pos2(x + 1., pinned.y + 2.),
                            vec2((end - x - 3.).max(5.), cue_h - 3.),
                        );
                        if !p.clip_rect().intersects(cue) {
                            continue;
                        }
                        let proposed = index >= self.project.cues.len();
                        let col = if proposed {
                            ACCENT
                        } else if c.lyric {
                            PINK
                        } else {
                            AMBER
                        };
                        p.rect_filled(
                            cue,
                            3.,
                            PANEL.lerp_to_gamma(
                                col,
                                if self.dock == Dock::Cues && index == self.selected_cue {
                                    0.20
                                } else {
                                    0.07
                                },
                            ),
                        );
                        p.rect_filled(
                            Rect::from_min_size(cue.min, vec2(3., cue.height())),
                            2.,
                            col,
                        );
                        if cue.width() > 20. {
                            let preview = c
                                .text
                                .lines()
                                .map(str::trim)
                                .find(|line| !line.is_empty())
                                .unwrap_or(if c.lyric { "Lyric" } else { "Note" });
                            let mut job = eframe::egui::text::LayoutJob::simple_singleline(
                                preview.into(),
                                bold(12.),
                                FG,
                            );
                            job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(
                                cue.width() - 14.,
                            );
                            let g = p.layout_job(job);
                            let pos = ink_origin(&g, cue.left_center() + vec2(9., 0.), Align::Min);
                            p.with_clip_rect(p.clip_rect().intersect(cue))
                                .galley(pos, g, FG);
                        }
                        let cue_hit = ui.interact(
                            cue.intersect(view),
                            ui.id().with(("cue", k)),
                            Sense::click(),
                        );
                        if !proposed {
                            menu.ruler(&cue_hit, self, x0, ppb, Some(index));
                        }
                        if cue_hit.on_hover_text(&c.text).clicked() {
                            if proposed {
                                continue;
                            }
                            self.selected_cue = index;
                            self.panes.collapsed = false;
                            self.dock = Dock::Cues
                        }
                    }
                }
                timeline_grid(
                    &p,
                    self.transport_meter(),
                    Rect::from_min_max(pos2(x0, lane_top), r.max),
                    ppb,
                    pinned.y + 14. + cue_h,
                );
                if self.project.repeat {
                    let x = x0 + self.project.loop_start * ppb;
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(x, lane_top - 4.),
                            vec2((self.project.loop_end - self.project.loop_start) * ppb, 3.),
                        ),
                        1.,
                        ACCENT,
                    );
                }
                let hit = ui
                    .interact(
                        ruler.intersect(view),
                        ui.id().with("ruler"),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                menu.ruler(&hit, self, x0, ppb, None);
                self.ruler_input(&hit, x0, ppb, 0.);
                if hit.clicked() || hit.drag_stopped() {
                    let b = self.cursor_beat();
                    self.ghost.arrange(b, None, true);
                }
                self.ghost.label(&p, pos2(x0, pinned.y), ppb);
                let timeline = p.clone();
                let prev_clip = ui.clip_rect();
                let body = Rect::from_min_max(pos2(pinned.x, lane_top), r.max);
                ui.set_clip_rect(prev_clip.intersect(body));
                let header = ui.painter().clone();
                let view = view.intersect(body);
                let mut band = None;
                let p = header.with_clip_rect(header.clip_rect().intersect(view));
                for i in 0..self.project.tracks.len() {
                    let y = y0 + i as f32 * row;
                    let head = Rect::from_min_size(pos2(pinned.x, y), vec2(left, row));
                    if !ui.is_rect_visible(Rect::from_min_size(head.min, vec2(w, row))) {
                        continue;
                    }
                    let col = context::tint(self.project.tracks[i].tint, color(i));
                    let hp = &header;
                    let selected = i == self.track;
                    let id = ui.id().with(("track", i));
                    if !self.panes.tracks_hidden {
                        hp.rect_filled(head, 0., if selected { shade(col, 0.21) } else { PANEL });
                        hp.rect_filled(
                            Rect::from_min_size(head.min + vec2(1., 4.), vec2(3., row - 8.)),
                            2.,
                            col,
                        );
                        line(
                            hp,
                            head.min,
                            pos2(r.right(), y),
                            Color32::from_rgb(39, 44, 63),
                        );
                        let name_rect = Rect::from_min_max(
                            head.min + vec2(if left > 180. { 42. } else { 11. }, 0.),
                            head.max - vec2(59., 0.),
                        );
                        let names = hp.with_clip_rect(hp.clip_rect().intersect(name_rect));
                        let t = &self.project.tracks[i];
                        if left > 180. {
                            let pos = head.left_center() + vec2(22., 0.);
                            icon(hp, pos, Icon::Instrument(t.sound), col);
                        }
                        for (label, dy, font, ink) in [
                            (t.name.as_str(), -9., bold(13.5), FG),
                            (t.sound.name(), 10., FontId::proportional(11.6), DIM),
                        ] {
                            let mut job = eframe::egui::text::LayoutJob::simple_singleline(
                                label.into(),
                                font,
                                ink,
                            );
                            job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(
                                name_rect.width() - 4.,
                            );
                            let g = names.layout_job(job);
                            names.galley(
                                ink_origin(&g, name_rect.left_center() + vec2(0., dy), Align::Min),
                                g,
                                ink,
                            );
                        }
                        if row > 58. {
                            level(
                                hp,
                                Rect::from_min_size(
                                    head.right_center() + vec2(-54., 17.),
                                    vec2(47., 3.),
                                ),
                                self.levels.get(i).copied().unwrap_or_default(),
                                false,
                            );
                        }
                        let name_hit = ui.interact(name_rect, id, Sense::click());
                        menu.track(&name_hit, self, i);
                        if name_hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            self.select(i, (!t.clips.is_empty()).then_some(0))
                        }
                        let t = &mut self.project.tracks[i];
                        for (dx, key, on, accent) in [
                            (43., "M", &mut t.mute, AMBER),
                            (17., "S", &mut t.solo, MINT),
                        ] {
                            let rect = Rect::from_center_size(
                                head.right_center() - vec2(dx, 0.),
                                vec2(24., 25.),
                            );
                            if latch(ui, id.with(key), rect, key, *on, accent).clicked() {
                                *on = !*on
                            }
                        }
                    } else {
                        line(
                            hp,
                            head.min,
                            pos2(r.right(), y),
                            Color32::from_rgb(39, 44, 63),
                        );
                        hp.rect_filled(
                            Rect::from_min_size(head.min + vec2(1., 4.), vec2(3., row - 8.)),
                            1.,
                            col,
                        );
                    }
                    let lane = Rect::from_min_max(pos2(x0, y), pos2(r.right(), y + row));
                    let empty = ui.interact(
                        lane.intersect(view),
                        id.with("lane"),
                        Sense::click_and_drag(),
                    );
                    if let Some(rect) = selection::marquee(&empty, &p) {
                        band = Some(rect);
                    }
                    menu.grid(&empty, &self.project, i, x0, ppb, self.snap);
                    let t = &mut self.project.tracks[i];
                    if empty.double_clicked()
                        && t.sound != Sound::Audio
                        && let Some(pos) = empty.interact_pointer_pos()
                    {
                        let clip = pattern(&meter, (pos.x - x0) / ppb);
                        if t.fits(clip.start, clip.length, None) {
                            t.clips.push(clip);
                            let n = t.clips.len() - 1;
                            self.select(i, Some(n));
                            self.dock = Dock::Editor;
                        } else {
                            self.status = "Choose an empty bar for a new clip".into();
                        }
                    }
                    for j in 0..self.project.tracks[i].clips.len() {
                        let t = &self.project.tracks[i];
                        let c = &t.clips[j];
                        let rect = Rect::from_min_size(
                            pos2(x0 + c.start * ppb + 1., y + 3.),
                            vec2((c.length * ppb - 2.).max(4.), row - 6.),
                        );
                        if !p.clip_rect().intersects(rect)
                            && !(selected && self.clip == Some(j) && self.drag.is_some())
                        {
                            continue;
                        }
                        let response = ui
                            .interact(rect.intersect(view), id.with(j), Sense::click_and_drag())
                            .on_hover_cursor(CursorIcon::Grab);
                        menu.clip(&response, self, i, j);
                        let resize = ui.input(|i| {
                            i.pointer
                                .press_origin()
                                .is_some_and(|pos| on_edge(rect, pos, 7.))
                        });
                        draw_clip(
                            &p,
                            rect,
                            c,
                            &self.project,
                            context::tint(c.tint, col),
                            (selected && self.clip == Some(j))
                                || self.clips_selected.contains(&(i, j)),
                            t.mute || c.muted,
                        );
                        let original = (c.start, c.length, if resize { 1 } else { 0 });
                        if response
                            .hover_pos()
                            .is_some_and(|pos| on_edge(rect, pos, 7.))
                            || response.dragged() && self.drag.is_some_and(|d| d.2 == 1)
                        {
                            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                        }
                        if response.drag_stopped()
                            && let Some((_, old_length, 1)) = self.drag
                            && c.length > old_length
                        {
                            self.ghost.arrange(c.start + old_length, None, false);
                        }
                        if response.clicked()
                            || response.drag_started_by(PointerButton::Primary)
                            || response.secondary_clicked()
                        {
                            self.pick_clip(i, j, &response);
                            self.dock = Dock::Editor;
                            if response.drag_started() {
                                self.drag = Some(original)
                            }
                        }
                        if response.dragged()
                            && let Some((start, len, edge)) = self.drag
                        {
                            let dx = ui.input(|i| {
                                i.pointer
                                    .interact_pos()
                                    .zip(i.pointer.press_origin())
                                    .map(|(a, b)| a - b)
                                    .unwrap_or_default()
                                    .x
                            });
                            let t = &mut self.project.tracks[i];
                            let (pos, size) = if edge == 0 {
                                (
                                    snap_at(&meter, 0., start + dx / ppb, self.snap)
                                        .clamp(0., MAX_BEATS - len),
                                    len,
                                )
                            } else {
                                let min = t.clips[j]
                                    .notes
                                    .iter()
                                    .map(|n| n.start + 0.01)
                                    .fold(0.25, f32::max);
                                (
                                    start,
                                    (snap_at(&meter, start, start + len + dx / ppb, self.snap)
                                        - start)
                                        .max(min)
                                        .min(MAX_BEATS - start),
                                )
                            };
                            if edge == 0 && self.clips_selected.len() > 1 {
                                let delta = pos - t.clips[j].start;
                                self.move_clips(delta);
                            } else if t.fits(pos, size, Some(j)) {
                                t.clips[j].start = pos;
                                t.clips[j].length = size;
                            } else {
                                self.status = "Clips on one track need separate time ranges".into()
                            }
                        }
                    }
                }
                if let Some(b) = band {
                    let mut ids = std::collections::BTreeSet::new();
                    for (i, t) in self.project.tracks.iter().enumerate() {
                        for (j, c) in t.clips.iter().enumerate() {
                            if b.intersects(Rect::from_min_size(
                                pos2(x0 + c.start * ppb + 1., y0 + i as f32 * row + 3.),
                                vec2((c.length * ppb - 2.).max(4.), row - 6.),
                            )) {
                                ids.insert((i, j));
                            }
                        }
                    }
                    self.set_clips(ids, None);
                }
                self.ghost.clips(&p, pos2(x0, y0), ppb, row);
                if let Some(proposal) = self.producer.preview() {
                    for (i, t) in proposal.tracks.iter().enumerate() {
                        for (j, c) in t.clips.iter().enumerate() {
                            if self.project.tracks.get(i).and_then(|t| t.clips.get(j)) == Some(c) {
                                continue;
                            }
                            let y = y0 + i as f32 * row;
                            if i >= self.project.tracks.len() {
                                text(
                                    &header,
                                    pos2(pinned.x + 14., y + row / 2.),
                                    Align2::LEFT_CENTER,
                                    &t.name,
                                    14.,
                                    PINK,
                                );
                            }
                            let rect = Rect::from_min_size(
                                pos2(x0 + c.start * ppb + 1., y + 3.),
                                vec2((c.length * ppb - 2.).max(4.), row - 6.),
                            );
                            draw_clip(&p, rect, c, proposal, PINK, true, false);
                            gradient(&p, Rect::from_min_size(rect.min, vec2(rect.width(), 3.)));
                            if rect.width() > 50. {
                                icon(&p, rect.right_top() + vec2(-13., 10.), Icon::Stars, BASE)
                            }
                        }
                    }
                }
                if self.project.tracks.is_empty() && self.producer.preview().is_none() {
                    text(
                        &p,
                        r.center() - vec2(0., 14.),
                        Align2::CENTER_CENTER,
                        "Start with a sound",
                        19.,
                        FG,
                    );
                    text(
                        &p,
                        r.center() + vec2(0., 14.),
                        Align2::CENTER_CENTER,
                        "Add a track, drop audio or MIDI, or ask the Producer.",
                        14.,
                        DIM,
                    )
                }
                ui.set_clip_rect(prev_clip);
                playhead(
                    &timeline,
                    x0 + self.cursor_beat() * ppb,
                    pinned.y,
                    r.bottom(),
                )
            });
        self.lane.offset = scroll.state.offset.x;
        if !self.panes.tracks_hidden {
            let area = scroll.inner_rect;
            let x = area.left() + left;
            let handle = Rect::from_x_y_ranges(x - 6. ..=x + 1., area.y_range());
            let hit = ui
                .interact(
                    handle,
                    ui.id().with("track divider"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text("Drag to resize track headers · Double-click to reset");
            let active = hit.dragged() || hit.hovered();
            let ink = if active { ACCENT } else { BORDER };
            ui.painter()
                .vline(x - 0.5, area.y_range(), Stroke::new(1.0_f32, ink));
            let grip =
                Rect::from_center_size(pos2(x - 1.5, area.top() + cue_h + 15.), vec2(3., 17.));
            ui.painter().rect_filled(
                grip,
                1.5,
                if active {
                    ACCENT
                } else {
                    DIM.gamma_multiply(0.55)
                },
            );
            if hit.double_clicked() {
                self.panes.track_width = None;
                ui.ctx().request_repaint();
            } else if hit.dragged()
                && let Some(pos) = hit.interact_pointer_pos()
            {
                self.panes.track_width =
                    Some((pos.x - area.left()).clamp(152., (width - 400.).clamp(152., 420.)));
                ui.ctx().request_repaint();
            }
        }
        menu.apply(self);
    }
    pub fn dock_ui(&mut self, ui: &mut Ui) {
        let sound = self.project.tracks.get(self.track).map(|t| t.sound);
        let folded = self.panes.collapsed;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.),
            Layout::left_to_right(Align::Center),
            |ui| {
                let editor = match sound {
                    Some(Sound::Drums) => "Step grid",
                    Some(Sound::Audio) => "Audio",
                    _ => "Piano roll",
                };
                for (d, name) in [
                    (Dock::Editor, editor),
                    (Dock::Mixer, "Mixer"),
                    (Dock::Automation, "Automation"),
                    (Dock::Cues, "Notes & lyrics"),
                ] {
                    let active = !folded && self.dock == d;
                    let response = tab(ui, name, active);
                    if response.clicked() {
                        self.dock = d;
                        self.panes.collapsed = false;
                        ui.ctx().request_repaint();
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (glyph, hint) = if folded {
                        (Icon::Expand, "Expand editor")
                    } else {
                        (Icon::Collapse, "Collapse editor")
                    };
                    if tool(ui, glyph, hint).clicked() {
                        self.panes.collapsed = !folded;
                        toggle_sound(ui.ctx(), folded);
                        ui.ctx().request_repaint();
                    }
                    if folded {
                        return;
                    }
                    if self.dock == Dock::Editor && self.selected().is_some() {
                        if !matches!(sound, Some(Sound::Drums | Sound::Audio)) {
                            self.piano_tools(ui);
                        }
                        if control(
                            ui,
                            Icon::Copy,
                            "Duplicate",
                            shortcut!("Duplicate clip · ", "D"),
                            Color32::TRANSPARENT,
                            DIM,
                        )
                        .clicked()
                        {
                            self.duplicate()
                        }
                        ui.ink_menu_button("Clip", |ui| {
                            if let Some(j) = self.clip
                                && let Some(original) = self.selected()
                            {
                                let mut draft = original.clone();
                                let c = &mut draft;
                                field(ui, &mut c.name, 170., 60);
                                inspector(
                                    ui,
                                    "Start beat",
                                    &mut c.start,
                                    0.0..=MAX_BEATS - c.length,
                                    0.05,
                                );
                                let min =
                                    c.notes.iter().map(|n| n.start + 0.001).fold(0.01, f32::max);
                                inspector(
                                    ui,
                                    "Beats",
                                    &mut c.length,
                                    min..=MAX_BEATS - c.start,
                                    0.05,
                                );
                                ui.add(switch(&mut c.muted, "Mute clip", AMBER));
                                if *original != draft {
                                    if (original.start, original.length)
                                        == (draft.start, draft.length)
                                        || self.project.tracks[self.track].fits(
                                            draft.start,
                                            draft.length,
                                            Some(j),
                                        )
                                    {
                                        self.project.tracks[self.track].clips[j] = draft;
                                    } else {
                                        self.status =
                                            "Clips on one track need separate time ranges".into();
                                    }
                                }
                            }
                            if ui.ink_button("Delete clip").clicked() {
                                self.note = None;
                                self.delete_selection();
                                ui.close()
                            }
                        });
                    }
                    if let Some(t) = self.project.tracks.get(self.track) {
                        let mut title = t.name.chars().take(14).collect::<String>();
                        if t.name.chars().count() > 14 {
                            title.push('…')
                        }
                        ui.ink_menu_button(RichText::new(title).color(color(self.track)), |ui| {
                            let t = &mut self.project.tracks[self.track];
                            field(ui, &mut t.name, 165., 60);
                            if t.sound != Sound::Audio {
                                for sound in Sound::SYNTHS {
                                    if ui.ink_selectable(t.sound == sound, sound.name()).clicked() {
                                        t.sound = sound;
                                        ui.close()
                                    }
                                }
                                if ui.ink_button("Add clip in this bar").clicked() {
                                    let clip = pattern(&self.project.meter, self.beat);
                                    if !t.fits(clip.start, clip.length, None) {
                                        self.status = "Move the playhead to an empty bar".into();
                                        ui.close();
                                        return;
                                    }
                                    t.clips.push(clip);
                                    let n = t.clips.len() - 1;
                                    self.select(self.track, Some(n));
                                    self.dock = Dock::Editor;
                                    ui.close()
                                }
                            }
                            if ui.ink_button("Remove track").clicked() {
                                let removed = self.track;
                                self.project.tracks.remove(removed);
                                self.project.remap(|k| {
                                    (k != removed).then(|| k - usize::from(k > removed))
                                });
                                self.select(self.track, None);
                                ui.close()
                            }
                        });
                    }
                });
            },
        );
        if folded || self.panes.collapsed {
            return;
        }
        ui.separator();
        match self.dock {
            Dock::Cues => self.cues(ui),
            Dock::Mixer => self.mixer(ui),
            Dock::Automation => self.automation_ui(ui),
            Dock::Editor => match self.selected() {
                None => {
                    ui.centered_and_justified(|ui| {
                        label(ui, "Select a clip or double-click an empty bar to add one.")
                    });
                }
                Some(c) if c.sample.is_some() => {
                    ScrollArea::vertical().show(ui, |ui| self.audio_controls(ui));
                }
                _ => self.roll(ui, sound == Some(Sound::Drums)),
            },
        }
    }
    fn audio_controls(&mut self, ui: &mut Ui) {
        let Some(original) = self.selected() else {
            return;
        };
        let mut draft = original.clone();
        let c = &mut draft;
        ui.horizontal(|ui| {
            ui.add(switch(&mut c.reverse, "Reverse", ACCENT));
            ui.add(switch(&mut c.repeat, "Loop sample", MINT));
        });
        ui.columns(2, |cols| {
            inspector(&mut cols[0], "Offset (s)", &mut c.offset, 0.0..=8192., 0.01);
            inspector(
                &mut cols[0],
                "Pitch (st)",
                &mut c.semitones,
                -36.0..=36.,
                0.1,
            );
            inspector(&mut cols[0], "Gain (dB)", &mut c.gain_db, -60.0..=12., 0.1);
            inspector(&mut cols[1], "Fade in (s)", &mut c.fade_in, 0.0..=60., 0.01);
            inspector(
                &mut cols[1],
                "Fade out (s)",
                &mut c.fade_out,
                0.0..=60.,
                0.01,
            );
        });
        if original != &draft {
            *self.selected_mut().unwrap() = draft;
        }
        label(
            ui,
            "Drag the clip to move it. Drag its right edge to trim or extend it.",
        );
    }
    fn roll(&mut self, ui: &mut Ui, drums: bool) {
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
fn playhead(p: &Painter, x: f32, y: f32, bottom: f32) {
    line(p, pos2(x, y), pos2(x, bottom), FG);
    p.add(Shape::convex_polygon(
        vec![pos2(x - 5., y), pos2(x + 5., y), pos2(x, y + 7.)],
        FG,
        Stroke::NONE,
    ));
}
