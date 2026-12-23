//! Shared popup controls and pointer handling for the timeline editors.

use super::*;

/// Capture the target on opening. Moving to a menu item must not move the edit.
pub(crate) fn opening_position(hit: &Response) -> Option<Pos2> {
    hit.interact_pointer_pos()
        .filter(|_| hit.secondary_clicked())
}

/// A grid step in beats as musicians write it, such as 1/16.
pub(crate) fn grid_label(step: f32) -> String {
    format!("1/{}", (4. / step).round() as u32)
}

pub(crate) fn snap_spacing(ui: &mut Ui, step: &mut f32, tooltip: Option<&str>, open: bool) {
    let mut button = ui.add(
        InkButton::new(grid_label(*step))
            .min_size(vec2(63., 0.))
            .dropdown(),
    );
    if let Some(text) = tooltip {
        button = button.on_hover_text(text);
    }
    if open {
        Popup::open_id(&button.ctx, Popup::default_response_id(&button));
    }
    Popup::menu(&button).width(button.rect.width()).show(|ui| {
        for n in [4, 8, 16, 32] {
            ui.ink_selectable_value(step, 4. / n as f32, format!("1/{n}"));
        }
    });
}

pub(crate) fn item(ui: &mut Ui, name: &str, key: &str, disabled: Option<&str>) -> bool {
    crate::skin::menu_row(ui, name, key, disabled, vec2(202., 24.))
}

pub(super) fn clicked(ui: &mut Ui, name: &str) -> bool {
    item(ui, name, "", None)
}
