//! The rack: steps for every instrument and drum side by side.
use super::*;
use crate::{
    edit::{
        RackPattern, RackRow, fill_pattern_row, fill_rack_row, rack_rows, rack_step,
        set_pattern_step, set_rack_step,
    },
    model::HexId,
};
use std::collections::HashMap;

mod patterns;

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
    /// The pattern on screen and the beat where the copy being edited starts.
    pattern: Option<HexId>,
    place: f32,
    /// Where the steps are on screen.
    #[cfg(test)]
    grid: Rect,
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
            pattern: None,
            place: 0.,
            #[cfg(test)]
            grid: Rect::NOTHING,
        }
    }
}
/// Sets one step of the pattern on screen, or of the song.
fn put(
    p: &mut Project,
    pattern: Option<(HexId, f32)>,
    row: (usize, u8),
    beat: f32,
    step: f32,
    velocity: Option<f32>,
) -> anyhow::Result<Option<usize>> {
    match pattern {
        Some((id, start)) => set_pattern_step(p, id, start, row, beat - start, step, velocity),
        None => set_rack_step(p, row, beat, step, velocity),
    }
}
impl Rack {
    fn target(&self) -> Option<(HexId, f32)> {
        self.pattern.map(|id| (id, self.place))
    }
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
    #[cfg(test)]
    pub(crate) fn rack_shows(&self) -> Option<HexId> {
        self.rack.pattern
    }
    #[cfg(test)]
    pub(crate) fn rack_grid(&self) -> Rect {
        self.rack.grid
    }
    fn rack_tools(
        &mut self,
        ui: &mut Ui,
        last: u32,
        pattern: Option<&RackPattern>,
        range: std::ops::Range<f32>,
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let tight = ui.available_width() < patterns::TIGHT;
            self.rack_bar(ui, pattern, range);
            ui.add_space(8.);
            if let Some(r) = pattern {
                self.rack_places(ui, r);
                ui.add_space(8.);
                let label = Snap::from(self.rack.shown).label();
                let same = Some("Same as editor");
                menu::grid_choice(ui, &mut self.rack.step, &label, same, "Step length", false);
                ui.add_space(8.);
                self.rack_loop(ui, r, tight);
                return;
            }
            let rack = &mut self.rack;
            if ui
                .add_enabled_ui(rack.first > 1, |ui| tool(ui, Icon::Back, "Previous bars"))
                .inner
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
                .add_enabled_ui(end < last, |ui| tool(ui, Icon::Unfold, "Next bars"))
                .inner
                .clicked()
            {
                rack.first = (rack.first + rack.bars).min(last);
                rack.follow = false;
            }
            ui.add_space(8.);
            segments(
                ui,
                &mut rack.bars,
                &[(1, "1 bar"), (2, "2 bars"), (4, "4 bars")],
            );
            ui.add_space(8.);
            let label = Snap::from(rack.shown).label();
            let same = Some("Same as editor");
            menu::grid_choice(ui, &mut rack.step, &label, same, "Step length", false);
            ui.add_space(8.);
            ui.add(switch(&mut rack.follow, "Follow playhead", MINT))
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
        let pattern = self.rack_pattern();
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
        let (from, to) = match &pattern {
            Some(r) => (self.rack.place, self.rack.place + r.length),
            None => (
                meter.bar_start(self.rack.first),
                meter
                    .bar_end((self.rack.first + self.rack.bars - 1).min(last))
                    .min(MAX_BEATS),
            ),
        };
        // Very short steps over many bars would be too thin to click.
        let mut step = self.rack.step.unwrap_or(self.snap).step().clamp(0.125, 2.);
        while (to - from) / step > MAX_STEPS as f32 {
            step *= 2.;
        }
        self.rack.shown = step;
        self.rack_tools(ui, last, pattern.as_ref(), from..to);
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
                #[cfg(test)]
                {
                    self.rack.grid = grid;
                }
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
                // Every copy of a pattern plays the same steps.
                let mut cursor = self.cursor_beat();
                if let Some(r) = &pattern {
                    let places = r.places(&self.project);
                    let heard = |at: &&f32| (**at..**at + r.length).contains(&cursor);
                    if let Some(at) = places.iter().find(heard) {
                        cursor += from - at;
                    }
                }
                let cursor = (cursor - from) / (to - from);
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
                let (left, right, by, press) = ui.input(|i| {
                    let p = &i.pointer;
                    let down = (p.primary_down(), p.secondary_down());
                    (down.0, down.1, p.delta(), p.press_origin())
                });
                // The right button clears once it moves, and opens a menu when
                // it does not.
                let wipes = right && hit.dragged_by(PointerButton::Secondary);
                if !left && !right {
                    self.rack.stroke = None;
                } else if (left || wipes)
                    && hit.is_pointer_button_down_on()
                    && let Some(pos) = hit.interact_pointer_pos()
                    && (self.rack.stroke.is_some() || grid.contains(pos))
                {
                    // The step under the press goes as well, however slow the start.
                    let by = match press {
                        Some(press) if wipes && self.rack.stroke.is_none() => pos - press,
                        _ => by,
                    };
                    if wipes {
                        self.rack.stroke = Some(false);
                    }
                    // A quick stroke passes over steps between two frames.
                    let begun = self.rack.stroke.is_some();
                    let back = if begun { by } else { Vec2::ZERO };
                    let jumps = (back.x.abs() / cell).max(back.y.abs() / ROW).ceil() as usize;
                    for n in (0..=jumps).rev() {
                        let part = n as f32 / jumps.max(1) as f32;
                        let (k, beat) = place(pos - back * part);
                        let row = &rows[k];
                        let old = rack_step(&self.project.tracks[row.track], row.pitch, beat, step);
                        let begins = self.rack.stroke.is_none();
                        let on = *self.rack.stroke.get_or_insert(old.is_none());
                        if on != old.is_some() {
                            self.rack_stroke(row, beat, step, on, begins);
                        }
                    }
                }
                if right && hit.is_pointer_button_down_on() {
                    // From the press on, so that the stroke is one undo step.
                    // Picking the clips it changes lets go of the eraser.
                    self.eraser = Some(draw::Eraser::Armed);
                }
            });
    }

    fn rack_stroke(&mut self, row: &RackRow, beat: f32, step: f32, on: bool, begins: bool) {
        let velocity = on.then_some(self.velocity);
        let mut next = self.project.clone();
        let to = self.rack.target();
        let at = (row.track, row.pitch);
        match put(&mut next, to, at, beat, step, velocity) {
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
                if let Some(r) = self.rack_pattern() {
                    let first = clip.map(|j| (row.track, j));
                    self.pick_place(&r, self.rack.place, first);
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
            let mut level = velocity * 127.;
            number_entry(ui, "Velocity", &mut level, 1.0..=127.);
            if (level - velocity * 127.).abs() > 0.01 {
                let v = Some(level / 127.);
                let at = (row.track, row.pitch);
                let to = self.rack.target();
                self.arrange_edit(|p| {
                    put(p, to, at, beat, step, v)?;
                    Ok("Changed a step".into())
                });
            }
            if menu_item(ui, "Clear step", None) {
                let at = (row.track, row.pitch);
                let to = self.rack.target();
                self.arrange_edit(|p| {
                    put(p, to, at, beat, step, None)?;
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
        // Every row of a kit says whose it is, quieter after the first.
        let width = split - r.left() - 16.;
        let ink = if lead { FG } else { DIM };
        line(r.left() + 11., width, &t.name, bold(12.5), ink);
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
                    let to = self.rack.target();
                    self.arrange_edit(|p| match to {
                        Some((id, start)) => {
                            fill_pattern_row(p, id, start, at, step, every, velocity)
                        }
                        None => fill_rack_row(p, at, range, step, every, velocity),
                    });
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
            let key = Rect::from_center_size(r.right_center() - vec2(20., 0.), vec2(24., 24.));
            let t = &mut self.project.tracks[row.track];
            if latch(ui, id.with("mute"), key, "M", t.mute, AMBER).clicked() {
                t.mute ^= true;
            }
        }
    }
}
