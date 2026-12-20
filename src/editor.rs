//! Shared editor UI primitives and entry points for timeline consumers.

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

mod arrangement;
mod clip;
mod dock;
mod roll;
mod timeline;

use timeline::{grid_cell, pattern, playhead};
pub(crate) use timeline::{snap_at, timeline_grid};

fn on_edge(r: Rect, p: Pos2, width: f32) -> bool {
    p.x > r.right() - width.min(r.width() / 3.)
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
