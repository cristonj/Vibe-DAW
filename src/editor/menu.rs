//! Shared popup controls and pointer handling for the timeline editors.

use super::*;

/// Capture the target on opening. Moving to a menu item must not move the edit.
pub(crate) fn opening_position(hit: &Response) -> Option<Pos2> {
    hit.interact_pointer_pos()
        .filter(|_| hit.secondary_clicked())
}

/// Every place that picks a grid shows the same list.
pub(crate) fn grid_menu(ui: &mut Ui, grid: &mut Snap, tooltip: &str, open: bool) {
    let mut choice = Some(*grid);
    let label = grid.label();
    grid_choice(ui, &mut choice, &label, None, tooltip, open);
    *grid = choice.unwrap_or(*grid);
}
/// For tools that need a length, so not Off or Bar.
pub(crate) fn step_menu(ui: &mut Ui, step: &mut f32) {
    let now = Snap::from(*step);
    ui.ink_menu_button(now.label(), |ui| {
        for (value, _, name) in Snap::ALL {
            if value.step() == f32::from(value) && ui.ink_selectable(now.is(value), name).clicked()
            {
                *step = value.step();
                ui.close();
            }
        }
    });
}
/// The same with a first entry that follows another grid.
pub(crate) fn grid_choice(
    ui: &mut Ui,
    grid: &mut Option<Snap>,
    label: &str,
    same: Option<&str>,
    tooltip: &str,
    open: bool,
) {
    let button = ui
        .add(InkButton::new(label).min_size(vec2(63., 0.)).dropdown())
        .on_hover_text(tooltip)
        .named(&format!("Snap · {label}"));
    if open {
        Popup::open_id(&button.ctx, Popup::default_response_id(&button));
    }
    Popup::menu(&button).width(120.).show(|ui| {
        if let Some(same) = same {
            ui.ink_selectable_value(grid, None, same);
        }
        for (value, _, name) in Snap::ALL {
            let on = grid.is_some_and(|g| g.is(value));
            if ui.ink_selectable(on, name).clicked() {
                *grid = Some(value);
            }
        }
    });
}

pub(crate) fn item(ui: &mut Ui, name: &str, key: &str, disabled: Option<&str>) -> bool {
    crate::skin::menu_row(ui, name, key, disabled, vec2(202., 24.))
}

pub(super) fn clicked(ui: &mut Ui, name: &str) -> bool {
    item(ui, name, "", None)
}
