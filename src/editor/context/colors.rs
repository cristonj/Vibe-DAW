//! Draft locally so dragging through the spectrum produces one undoable edit.
use super::*;
use eframe::egui::{
    containers::menu::{MenuConfig, SubMenu},
    ecolor::Hsva,
};

// Interpolate display RGB so the picked pixel agrees with the hex field.
fn rgb(hsv: Hsva) -> Color32 {
    let [r, g, b] = hsv.to_rgb().map(|v| (v * 255.).round() as u8);
    Color32::from_rgb(r, g, b)
}

fn spectrum(ui: &mut Ui, current: &mut Color32, id: Id) {
    let mut hsv = Hsva::from_rgb([current.r(), current.g(), current.b()].map(|v| v as f32 / 255.));
    if let Some(last) = ui.data(|d| d.get_temp::<Hsva>(id))
        && rgb(last) == *current
    {
        hsv = last;
    }
    let (plane, pick) = ui.allocate_exact_size(vec2(284., 164.), Sense::click_and_drag());
    let (strip, hue) = ui.allocate_exact_size(vec2(284., 18.), Sense::click_and_drag());
    for (hit, rect) in [(&pick, plane), (&hue, strip)] {
        if hit.hovered() || hit.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if (hit.clicked() || hit.dragged() || hit.is_pointer_button_down_on())
            && let Some(pos) = hit.interact_pointer_pos()
        {
            let x = remap_clamp(pos.x, rect.x_range(), 0.0..=1.);
            if rect == strip {
                hsv.h = x;
            } else {
                hsv.s = x;
                hsv.v = remap_clamp(pos.y, rect.y_range(), 1.0..=0.);
            }
            *current = rgb(hsv);
        }
    }
    ui.data_mut(|d| d.insert_temp(id, hsv));
    let p = ui.painter();
    let mut mesh = Mesh::default();
    // Six equal hue intervals and two overlaid ramps for saturation and value.
    for i in 0..=6 {
        let h = i as f32 / 6.;
        for y in [strip.top(), strip.bottom()] {
            mesh.colored_vertex(
                pos2(strip.left() + strip.width() * h, y),
                rgb(Hsva::new(h, 1., 1., 1.)),
            );
        }
        if i > 0 {
            let n = i * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n, n - 1, n + 1);
        }
    }
    let base = mesh.vertices.len() as u32;
    for (x, c) in [
        (plane.left(), Color32::WHITE),
        (plane.right(), rgb(Hsva::new(hsv.h, 1., 1., 1.))),
    ] {
        for y in [plane.top(), plane.bottom()] {
            mesh.colored_vertex(pos2(x, y), c);
        }
    }
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base + 2, base + 1, base + 3);
    p.add(mesh);
    surface(p, plane, &[Color32::TRANSPARENT, Color32::BLACK]);
    for (rect, x, y) in [(plane, hsv.s, 1. - hsv.v), (strip, hsv.h, 0.5)] {
        let center = rect.lerp_inside(vec2(x, y));
        p.circle_stroke(
            center,
            6.,
            Stroke::new(3.5_f32, Color32::from_black_alpha(160)),
        );
        p.circle_stroke(center, 6., Stroke::new(1.7_f32, FG));
    }
    let mut channels = [current.r(), current.g(), current.b()];
    ui.horizontal(|ui| {
        let (preview, _) = ui.allocate_exact_size(vec2(48., 26.), Sense::hover());
        ui.painter().rect_filled(preview, 5., *current);
        for (name, v) in ["R ", "G ", "B "].into_iter().zip(&mut channels) {
            ui.add(number_key(DragValue::new(v).prefix(name).speed(0.5)));
        }
    });
    let [r, g, b] = channels;
    *current = Color32::from_rgb(r, g, b);
}

fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

fn parse(s: &str) -> Option<Color32> {
    let digits = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if !matches!(digits.len(), 3 | 6) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Color32::from_hex(&format!("#{digits}")).ok()
}

fn swatches(ui: &mut Ui, colors: &[Color32], current: &mut Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        for &c in colors {
            let (r, hit) = ui.allocate_exact_size(Vec2::splat(23.), Sense::click());
            ui.painter().rect_filled(r, 6., c);
            if hit.hovered() || *current == c {
                ui.painter().rect_stroke(
                    r.expand(1.),
                    7.,
                    Stroke::new(1.5_f32, FG),
                    StrokeKind::Outside,
                );
            }
            if hit
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(hex(c))
                .clicked()
            {
                *current = c;
            }
        }
    });
}

/// Outer None leaves the selection alone. Inner None restores inheritance.
pub(crate) fn picker(ui: &mut Ui, initial: Color32) -> Option<Option<[u8; 3]>> {
    let hit = ui.add(
        InkButton::new("Color")
            .min_size(vec2(202., 24.))
            .right_text(">"),
    );
    let id = hit.id.with("color draft");
    let recent = Id::new("recent arrangement colors");
    let mut result = None;
    let open = SubMenu::new()
        .config(MenuConfig::default().close_behavior(PopupCloseBehavior::CloseOnClickOutside))
        .show(ui, &hit, |ui| {
            let (mut color, mut value) = ui
                .data(|d| d.get_temp::<(Color32, String)>(id))
                .unwrap_or_else(|| (initial, hex(initial)));
            let previous = color;
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.set_width(284.);
                ui.spacing_mut().slider_width = 284.;
                ui.spacing_mut().item_spacing.y = 7.;
                spectrum(ui, &mut color, id.with("hsv"));
                swatches(
                    ui,
                    &[
                        VIOLET,
                        PINK,
                        Color32::from_rgb(255, 128, 111),
                        AMBER,
                        Color32::YELLOW,
                        Color32::from_rgb(174, 245, 51),
                        MINT,
                        Color32::from_rgb(96, 184, 243),
                        Color32::WHITE,
                        Color32::BLACK,
                    ],
                    &mut color,
                );
                let mut history = ui
                    .data(|d| d.get_temp::<Vec<Color32>>(recent))
                    .unwrap_or_default();
                if !history.is_empty() {
                    label(ui, "Recent");
                    swatches(ui, &history, &mut color);
                }
                if previous != color {
                    value = hex(color);
                }
                ui.horizontal(|ui| {
                    ui.label("Hex");
                    let edit = field(ui, &mut value, 96., 12);
                    if edit.changed()
                        && let Some(c) = parse(&value)
                    {
                        color = c;
                    }
                    if tool(ui, Icon::Copy, "Copy hex").clicked() {
                        ui.ctx().copy_text(hex(color));
                    }
                    if ui.ink_button("Default").clicked() {
                        result = Some(None);
                    }
                });
                let valid = parse(&value).is_some();
                ui.horizontal(|ui| {
                    if ui.add_enabled(valid, InkButton::new("Apply")).clicked()
                        || valid && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        history.retain(|c| *c != color);
                        history.insert(0, color);
                        history.truncate(10);
                        ui.data_mut(|d| d.insert_temp(recent, history));
                        result = Some(Some([color.r(), color.g(), color.b()]));
                    }
                    if ui.ink_button("Cancel").clicked() {
                        ui.close();
                    }
                    if !valid {
                        label(ui, "Use #RGB or #RRGGBB");
                    }
                });
            });
            ui.data_mut(|d| d.insert_temp(id, (color, value)));
            if result.is_some() {
                ui.close();
            }
        });
    if open.is_none() || result.is_some() {
        ui.data_mut(|d| d.remove::<(Color32, String)>(id));
    }
    result
}
