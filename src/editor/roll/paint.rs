//! Drawing hits and notes by hand, and the small controls beside them.

use super::*;

/// The part of a note under the pointer.
pub(super) fn grip(r: Rect, at: Pos2, pitch: u8) -> NoteGrip {
    if on_edge(r, at, RESIZE_WIDTH) {
        NoteGrip::Right
    } else if at.x < r.left() + RESIZE_WIDTH.min(r.width() / 3.) {
        NoteGrip::Left
    } else {
        NoteGrip::Move(pitch)
    }
}

impl Studio {
    /// Fills or clears drum steps, and returns the last lane that changed.
    pub(super) fn paint_hits(
        &mut self,
        steps: Vec<(u8, std::ops::Range<f32>)>,
        on: bool,
    ) -> Option<u8> {
        let velocity = self.velocity;
        let mut changed = None;
        let c = self.selected_mut()?;
        for (pitch, cell) in steps {
            if cell.start < 0. || cell.start >= c.length {
                continue;
            }
            // Rounding must not put a hit in the step before its own.
            let inside = |n: &Note| {
                n.pitch == pitch && n.start >= cell.start - 1e-3 && n.start < cell.end - 1e-3
            };
            let there = c.notes.iter().any(inside);
            if there == on {
                continue;
            }
            if on {
                let long = (cell.end - cell.start).max(MIN_NOTE_BEATS);
                c.add(pitch, cell.start, long, velocity);
            } else {
                c.notes.retain(|n| !inside(n));
            }
            changed = Some(pitch);
        }
        if changed.is_some() {
            // The numbers of the notes have changed.
            self.note = None;
            self.notes_selected.clear();
        }
        changed
    }

    /// The velocity slider. Several notes change by the same amount.
    pub(super) fn velocity_field(&mut self, ui: &mut Ui, vel: &mut f32, accent: Color32) {
        let old = *vel;
        let left = ui.cursor().min;
        velocity_slider(ui, vel, accent);
        if self.note_indices().len() < 2 {
            return;
        }
        let id = ui.id().with("velocity from");
        let from = ui.data(|d| d.get_temp::<f32>(id));
        if !ui.input(|i| i.pointer.primary_down()) {
            ui.data_mut(|d| d.remove::<f32>(id));
        } else if from.is_none() && *vel != old {
            ui.data_mut(|d| d.insert_temp(id, old));
        }
        if let Some(from) = from {
            let by = units::signed((*vel - from) * 127., 0);
            Area::new(id)
                .order(Order::Tooltip)
                .interactable(false)
                .fixed_pos(left + vec2(0., 30.))
                .show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| label(ui, &format!("Vel {by}")));
                });
        }
    }

    /// Two arrows above the keys.
    pub(super) fn octave_buttons(&self, ui: &Ui, corner: Rect) -> i32 {
        let mut step = 0;
        for (k, name, by) in [
            (0., "View one octave lower", -12),
            (1., "View one octave higher", 12),
        ] {
            let size = vec2(corner.width() / 2., corner.height());
            let r = Rect::from_min_size(corner.min + vec2(k * size.x, 0.), size);
            let hit = ui
                .interact(r, ui.id().with(name), Sense::click())
                .on_hover_text(name)
                .on_hover_cursor(CursorIcon::PointingHand);
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
            let (c, tip) = (r.center(), if by > 0 { -2.5 } else { 2.5 });
            let ink = if hit.hovered() { FG } else { DIM };
            ui.painter().line(
                vec![c + vec2(-4., -tip), c + vec2(0., tip), c + vec2(4., -tip)],
                Stroke::new(1.5_f32, ink),
            );
            if hit.clicked() {
                step = by;
            }
        }
        step
    }
}
