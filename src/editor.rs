//! Shared editor UI primitives and entry points for timeline consumers.

use crate::skin::*;
use crate::{model::*, studio::*, units};
use eframe::egui::*;

pub(crate) mod arrangement;
#[path = "editor/audio/mod.rs"]
pub(crate) mod audio;
mod clip;
mod clipboard;
pub(crate) mod context;
pub(crate) mod cues;
mod dock;
mod grid;
pub(crate) mod key_picker;
pub(crate) mod menu;
mod note_menu;
mod position;
pub(crate) mod rack;
mod roll;
pub(crate) mod selection;
mod takes;
#[cfg(test)]
mod tests;
mod timeline;
pub(crate) mod tools;
mod tools_ui;
mod wave_paint;
pub(crate) mod zoom;

pub(crate) use grid::Snap;
pub(crate) use position::{length_value, position_field};
pub(crate) use roll::{NoteGrip, draw};
pub(crate) use timeline::timeline_grid;
use timeline::{pattern, playhead};
pub(crate) use zoom::FollowMode;

/// Keep at least two thirds of a short note or clip available for moving.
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
            ui.add(if name == "Length" {
                length_value(x).range(range)
            } else {
                DragValue::new(x).range(range).speed(speed).max_decimals(3)
            });
        });
    })
    .response
    .grouped(name);
}
