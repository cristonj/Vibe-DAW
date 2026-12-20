//! Context menus for switches and numeric controls.

use super::*;
pub(crate) fn menu_item(ui: &mut Ui, name: &str, disabled: Option<&str>) -> bool {
    let key = if matches!(name, "Delete" | "Delete point") {
        "Del"
    } else {
        ""
    };
    menu_row(ui, name, key, disabled, vec2(174., 23.))
}

/// One context-menu row with an optional shortcut. A disabled row explains
/// why on hover. Returns true, and closes the menu, when the row is clicked.
pub(crate) fn menu_row(
    ui: &mut Ui,
    name: &str,
    key: &str,
    disabled: Option<&str>,
    size: Vec2,
) -> bool {
    let mut button = InkButton::new(name).min_size(size);
    if !key.is_empty() {
        button = button.right_text(key);
    }
    let hit = ui.add_enabled(disabled.is_none(), button);
    if let Some(reason) = disabled {
        hit.on_disabled_hover_text(reason);
        return false;
    }
    if hit.clicked() {
        ui.close();
        return true;
    }
    false
}
pub(crate) fn number_entry(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) {
    ui.horizontal(|ui| {
        ui.label(name);
        if ui
            .add(
                DragValue::new(value)
                    .speed((*range.end() - *range.start()) / 500.)
                    .range(range),
            )
            .lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
        {
            ui.close();
        }
    });
}
pub(crate) fn switch_menu(hit: &Response, on: bool) -> Option<bool> {
    let mut result = None;
    hit.context_menu(|ui| {
        if menu_item(ui, if on { "Turn off" } else { "Turn on" }, None) {
            result = Some(!on);
        }
        let key = Id::new("control clipboard");
        if menu_item(ui, "Copy value", None) {
            ui.data_mut(|d| d.insert_temp(key, u8::from(on) as f32));
        }
        let value = ui.data(|d| d.get_temp::<f32>(key));
        if menu_item(
            ui,
            "Paste value",
            value.is_none().then_some("Copy a control value first"),
        ) {
            result = value.map(|v| v >= 0.5);
        }
    });
    result
}
pub(crate) fn value_menu(
    hit: &Response,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    automation: Option<bool>,
) -> bool {
    let mut edit = false;
    hit.context_menu(|ui| {
        let key = Id::new("control clipboard");
        let copied = ui.data(|d| d.get_temp::<f32>(key));
        if automation != Some(true) {
            if menu_item(ui, "Reset to default", None) {
                *value = default;
            }
            number_entry(ui, "Type value…", value, range.clone());
        }
        if menu_item(ui, "Copy value", None) {
            ui.data_mut(|d| d.insert_temp(key, *value));
            ui.ctx().copy_text(value.to_string());
        }
        if automation != Some(true)
            && menu_item(
                ui,
                "Paste value",
                copied.is_none().then_some("Copy a control value first"),
            )
        {
            *value = copied.unwrap().clamp(*range.start(), *range.end());
        }
        if automation.is_some() {
            edit = menu_item(ui, "Edit automation", None);
        }
    });
    edit
}
