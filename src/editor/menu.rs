//! Shared popup controls and pointer handling for the timeline editors.

use super::*;

/// Capture the target on opening. Moving to a menu item must not move the edit.
pub(crate) fn opening_position(hit: &Response) -> Option<Pos2> {
    hit.interact_pointer_pos()
        .filter(|_| hit.secondary_clicked())
}

pub(crate) fn snap_spacing(ui: &mut Ui, step: &mut f32, tooltip: Option<&str>, open: bool) {
    let mut button = ui.add(
        InkButton::new(format!("1/{}", (4. / *step) as u32))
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
    let mut button = InkButton::new(name).min_size(vec2(202., 24.));
    if !key.is_empty() {
        button = button.right_text(key)
    }
    let hit = ui.add_enabled(disabled.is_none(), button);
    if let Some(reason) = disabled {
        hit.on_disabled_hover_text(reason);
        false
    } else if hit.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

pub(super) fn clicked(ui: &mut Ui, name: &str) -> bool {
    item(ui, name, "", None)
}
