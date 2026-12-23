//! The rack: steps for every instrument and drum side by side.
use super::*;
use crate::edit::{RackRow, fill_rack_row, rack_rows, rack_step, set_rack_step};
use std::collections::HashMap;

const ROW: f32 = 28.;
const MAX_STEPS: usize = 128;

pub(crate) struct Rack {
    /// First bar shown, counted from one. Zero until the rack opens.
    first: u32,
    bars: u32,
    /// Turn the page with the song.
    follow: bool,
    /// Step length. None takes it from the editor grid.
    step: Option<Snap>,
    /// The step on screen, which is longer when the chosen one does not fit.
    shown: f32,
    /// Pitch of an instrument's line, by track.
    pitches: HashMap<u64, u8>,
    /// Kit lines that lost their last hit stay until the rack closes.
    kept: Vec<(u64, RackRow)>,
    /// Whether the current stroke sets or clears steps.
    stroke: Option<bool>,
}
impl Default for Rack {
    fn default() -> Self {
        Self {
            first: 0,
            bars: 1,
            follow: true,
            step: None,
            shown: 0.25,
            pitches: HashMap::new(),
            kept: vec![],
            stroke: None,
        }
    }
}
impl Rack {
    fn rows(&mut self, p: &Project) -> Vec<RackRow> {
        let mut rows = rack_rows(p, |id| self.pitches.get(&id).copied());
        self.kept
            .retain(|(id, _)| p.tracks.iter().any(|t| t.id.0 == *id));
        for (id, kept) in &self.kept {
            let track = p.tracks.iter().position(|t| t.id.0 == *id).unwrap();
            if !rows
                .iter()
                .any(|r| r.track == track && r.pitch == kept.pitch)
            {
                let after = rows.iter().rposition(|r| r.track <= track);
                let row = RackRow {
                    track,
                    ..kept.clone()
                };
                rows.insert(after.map_or(0, |i| i + 1), row);
            }
        }
        self.kept = rows
            .iter()
            .filter(|r| p.tracks[r.track].sound == Sound::Drums)
            .map(|r| (p.tracks[r.track].id.0, r.clone()))
            .collect();
        rows
    }
}

impl Studio {
    fn rack_tools(&mut self, ui: &mut Ui, last: u32) {
        ui.horizontal(|ui| {
            let rack = &mut self.rack;
            ui.spacing_mut().item_spacing.x = 4.;
            if ui
                .add_enabled(rack.first > 1, InkButton::new("‹"))
                .on_hover_text("Previous bars")
                .clicked()
            {
                rack.first = rack.first.saturating_sub(rack.bars).max(1);
                rack.follow = false;
            }
            let end = rack.first + rack.bars - 1;
            let name = if rack.bars == 1 {
                format!("Bar {end}")
            } else {
                format!("Bars {}–{end}", rack.first)
            };
            ui.add_sized([78., 27.], Label::new(title(name, 13.)));
            if ui
                .add_enabled(end < last, InkButton::new("›"))
                .on_hover_text("Next bars")
                .clicked()
            {
                rack.first = (rack.first + rack.bars).min(last);
                rack.follow = false;
            }
            ui.add_space(8.);
            for bars in [1, 2, 4] {
                let name = if bars == 1 {
                    "1 bar".to_owned()
                } else {
                    format!("{bars} bars")
                };
                if ui
                    .add(InkButton::selectable(rack.bars == bars, name))
                    .clicked()
                {
                    rack.bars = bars;
                }
            }
            ui.add_space(8.);
            let label = Snap::from(rack.shown).label();
            let same = Some("Same as editor");
            menu::grid_choice(ui, &mut rack.step, &label, same, "Step length", false);
            ui.add_space(8.);
            ui.add(switch(&mut rack.follow, "Follow", MINT))
                .on_hover_text("Turn the page with the song");
        });
    }

    pub(super) fn rack_ui(&mut self, ui: &mut Ui) {
        let rows = self.rack.rows(&self.project);
        if rows.is_empty() {
            ui.centered_and_justified(|ui| {
                label(ui, "Add an instrument or drum track to program steps.")
            });
            return;
        }
        let last = self.project.meter.bar_before(MAX_BEATS);
        let bar = self.project.meter.bar_at(self.cursor_beat());
        if self.rack.first == 0 {
            self.rack.first = bar;
        }
        let shown = self.rack.first..self.rack.first + self.rack.bars;
        if self.playing && self.rack.follow && !shown.contains(&bar) {
            self.rack.first = bar;
        }
        self.rack.first = self.rack.first.clamp(1, last);
        let meter = self.project.meter.clone();
        let from = meter.bar_start(self.rack.first);
        let to = meter
            .bar_end((self.rack.first + self.rack.bars - 1).min(last))
            .min(MAX_BEATS);
        // Very short steps over many bars would be too thin to click.
        let mut step = self.rack.step.unwrap_or(self.snap).step().clamp(0.125, 2.);
        while (to - from) / step > MAX_STEPS as f32 {
            step *= 2.;
        }
        self.rack.shown = step;
        self.rack_tools(ui, last);
        ui.add_space(2.);
        let steps = ((to - from) / step - 1e-3).ceil().max(1.) as usize;
        let names = if ui.available_width() < 620. {
            150.
        } else {
            214.
        };
        let bottom = 9.;
        ScrollArea::vertical()
            .id_salt("rack")
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let size = vec2(ui.available_width() - 10., rows.len() as f32 * ROW + bottom);
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                let grid =
                    Rect::from_min_max(area.min + vec2(names, 0.), area.max - vec2(0., bottom));
                let cell = grid.width() / steps as f32;
                let first = (viewport.top() / ROW).floor().max(0.) as usize;
                let until = ((viewport.bottom() / ROW).ceil().max(0.) as usize).min(rows.len());
                for k in first..until {
                    let top = area.top() + k as f32 * ROW;
                    let head = Rect::from_min_size(pos2(area.left(), top), vec2(names, ROW));
                    let lead = k == 0 || rows[k - 1].track != rows[k].track;
                    self.rack_head(ui, head, &rows[k], lead, from..to, step);
                    let t = &self.project.tracks[rows[k].track];
                    let ink = tint(t.tint, color(rows[k].track));
                    let quiet = t.mute || t.disabled;
                    for s in 0..steps {
                        let beat = from + s as f32 * step;
                        let bar = meter.bar_start(meter.bar_at(beat + 1e-3));
                        let unit = meter.signature_at(bar).unit();
                        let odd = ((beat - bar + 1e-3) / unit) as u32 % 2 == 1;
                        let r = Rect::from_min_size(
                            pos2(grid.left() + s as f32 * cell, top),
                            vec2(cell, ROW),
                        )
                        .shrink2(vec2((cell * 0.12).min(1.6), 2.5));
                        let hit = rack_step(t, rows[k].pitch, beat, step);
                        let base = if odd { BORDER } else { RAISED };
                        let fill = hit.map_or(base, |v| {
                            let lit = base.lerp_to_gamma(ink, 0.35 + 0.65 * v);
                            if quiet { lit.gamma_multiply(0.45) } else { lit }
                        });
                        ui.painter().rect_filled(r, 3., fill);
                    }
                }
                let cursor = (self.cursor_beat() - from) / (to - from);
                if (0.0..1.).contains(&cursor) {
                    let x = grid.left() + grid.width() * cursor;
                    ui.painter()
                        .vline(x, grid.y_range(), Stroke::new(1.5_f32, PLAYHEAD));
                }
                let hit = ui
                    .interact(grid, ui.id().with("steps"), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let place = |pos: Pos2| {
                    let pos = pos.clamp(grid.min, grid.max - Vec2::splat(0.5));
                    let row = ((pos.y - grid.top()) / ROW) as usize;
                    let s = ((pos.x - grid.left()) / cell) as usize;
                    (
                        row.min(rows.len() - 1),
                        from + s.min(steps - 1) as f32 * step,
                    )
                };
                self.rack_velocity(&hit, &rows, step, place);
                let down = ui.input(|i| i.pointer.primary_down());
                if !down {
                    self.rack.stroke = None;
                } else if hit.is_pointer_button_down_on()
                    && let Some(pos) = hit.interact_pointer_pos()
                    && (self.rack.stroke.is_some() || grid.contains(pos))
                {
                    let (k, beat) = place(pos);
                    let row = &rows[k];
                    let old = rack_step(&self.project.tracks[row.track], row.pitch, beat, step);
                    let begins = self.rack.stroke.is_none();
                    let on = *self.rack.stroke.get_or_insert(old.is_none());
                    if on != old.is_some() {
                        self.rack_stroke(row, beat, step, on, begins);
                    }
                }
            });
    }

    fn rack_stroke(&mut self, row: &RackRow, beat: f32, step: f32, on: bool, begins: bool) {
        let velocity = on.then_some(self.velocity);
        let mut next = self.project.clone();
        match set_rack_step(&mut next, (row.track, row.pitch), beat, step, velocity) {
            Ok(clip) => {
                self.project = next;
                if begins {
                    if self.track != row.track || (clip.is_some() && self.clip != clip) {
                        self.select(row.track, clip);
                    }
                    if on {
                        self.audition_note(row.pitch, self.velocity);
                    }
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn rack_velocity(
        &mut self,
        hit: &Response,
        rows: &[RackRow],
        step: f32,
        place: impl Fn(Pos2) -> (usize, f32),
    ) {
        let id = hit.id.with("velocity");
        if let Some(pos) = menu::opening_position(hit) {
            hit.ctx.data_mut(|d| d.insert_temp(id, place(pos)));
        }
        crate::skin::context_menu(hit, |ui| {
            let Some((k, beat)) = ui.data(|d| d.get_temp::<(usize, f32)>(id)) else {
                return;
            };
            let Some(row) = rows.get(k) else { return };
            let t = &self.project.tracks[row.track];
            let Some(velocity) = rack_step(t, row.pitch, beat, step) else {
                label(ui, "Click to add a step here");
                return;
            };
            let mut percent = velocity * 100.;
            number_entry(ui, "Velocity %", &mut percent, 1.0..=100.);
            if (percent - velocity * 100.).abs() > 0.01 {
                let v = Some(percent / 100.);
                let at = (row.track, row.pitch);
                self.arrange_edit(|p| {
                    set_rack_step(p, at, beat, step, v)?;
                    Ok("Changed a step".into())
                });
            }
            if menu_item(ui, "Clear step", None) {
                let at = (row.track, row.pitch);
                self.arrange_edit(|p| {
                    set_rack_step(p, at, beat, step, None)?;
                    Ok("Cleared a step".into())
                });
            }
        });
    }

    fn rack_head(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        row: &RackRow,
        lead: bool,
        range: std::ops::Range<f32>,
        step: f32,
    ) {
        let id = ui.id().with(("rack row", row.track, row.pitch));
        let t = &self.project.tracks[row.track];
        let col = tint(t.tint, color(row.track));
        let drums = t.sound == Sound::Drums;
        let hit = ui
            .interact(r.with_max_x(r.right() - 34.), id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{} · {} · Right-click for fills", t.name, row.name));
        let p = ui.painter();
        let face = r.shrink2(vec2(0., 1.)).with_max_x(r.right() - 4.);
        if self.track_lit(row.track) {
            p.rect_filled(face, 3., shade(col, 0.21));
        } else if hit.hovered() {
            p.rect_filled(face, 3., RAISED);
        }
        p.rect_filled(
            Rect::from_min_size(face.min, vec2(3., face.height())),
            1.,
            col,
        );
        let line = |x: f32, width: f32, words: &str, font: FontId, ink: Color32| {
            let mut job = text::LayoutJob::simple_singleline(words.into(), font, ink);
            job.wrap = text::TextWrapping::truncate_at_width(width);
            let g = p.layout_job(job);
            p.galley(ink_origin(&g, pos2(x, r.center().y), Align::Min), g, ink);
        };
        let split = r.left() + (r.width() - 34.) * 0.56;
        if lead {
            let width = split - r.left() - 16.;
            line(r.left() + 11., width, &t.name, bold(12.5), FG);
        }
        let width = r.right() - 38. - split;
        line(split, width, &row.name, FontId::proportional(12.), DIM);
        if hit.clicked() {
            self.pick_track(row.track, &hit);
            self.audition_note(row.pitch, self.velocity);
        }
        crate::skin::context_menu(&hit, |ui| {
            let at = (row.track, row.pitch);
            let velocity = self.velocity;
            for (name, every) in [
                ("Fill every step", 1),
                ("Fill every 2 steps", 2),
                ("Fill every 4 steps", 4),
                ("Fill every 8 steps", 8),
                ("Clear row", 0),
            ] {
                if menu_item(ui, name, None) {
                    let range = range.clone();
                    self.arrange_edit(|p| fill_rack_row(p, at, range, step, every, velocity));
                }
            }
            if !drums {
                ui.separator();
                let mut pitch = f32::from(row.pitch);
                number_entry(ui, "Pitch of this row", &mut pitch, 0.0..=127.);
                let track = self.project.tracks[row.track].id.0;
                self.rack.pitches.insert(track, pitch.round() as u8);
            }
        });
        if lead {
            let key = Rect::from_center_size(r.right_center() - vec2(20., 0.), vec2(24., 21.));
            let t = &mut self.project.tracks[row.track];
            if latch(ui, id.with("mute"), key, "M", t.mute, AMBER).clicked() {
                t.mute ^= true;
            }
        }
    }
}
