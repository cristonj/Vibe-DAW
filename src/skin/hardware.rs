//! Native console controls. All light comes from above the desk. A key has a
//! stationary socket, moving sidewall and top, with a separate lamp for latching.
use super::*;

#[cfg(test)]
mod tests;

const EDGE: Color32 = Color32::from_gray(74);
const ALLOY: Color32 = Color32::from_gray(172);

/// One vertex pair per gradient stop. The same geometry works for broad panels,
/// narrow recessed slots and the alternating ridges of the fader cap.
pub fn surface(p: &Painter, r: Rect, stops: &[Color32]) {
    if !r.is_positive() || !p.clip_rect().intersects(r) {
        return;
    }
    let mut m = Mesh::default();
    m.vertices.reserve(stops.len() * 2);
    m.indices.reserve(stops.len() * 6);
    for (i, &color) in stops.iter().enumerate() {
        let y = r.top() + r.height() * i as f32 / (stops.len() - 1) as f32;
        m.colored_vertex(pos2(r.left(), y), color);
        m.colored_vertex(pos2(r.right(), y), color);
        let n = (i * 2) as u32;
        if n >= 2 {
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n, n - 1, n + 1);
        }
    }
    p.add(m);
}
pub fn tinted_mask(
    p: &Painter,
    texture: &TextureHandle,
    rect: Rect,
    color: impl Fn(f32) -> Color32,
) {
    let mut layer = Mesh::with_texture(texture.id());
    for i in 0..=16 {
        let u = i as f32 / 16.;
        for v in [0., 1.] {
            let uv = pos2(u, v);
            let pos = rect.lerp_inside(uv.to_vec2());
            layer.vertices.push(epaint::Vertex {
                pos,
                uv,
                color: color(pos.x),
            });
        }
        if i > 0 {
            let n = i * 2;
            layer.add_triangle(n - 2, n - 1, n);
            layer.add_triangle(n, n - 1, n + 1);
        }
    }
    p.add(layer);
}

/// Shade across a console panel, from its left edge to its right.
const ACROSS: [(f32, f32); 4] = [(0., 0.38), (0.018, 0.), (0.94, 0.), (1., 0.28)];

/// Color down a console panel, from its top edge to its foot.
fn console_rows(base: Color32) -> [(f32, Color32); 5] {
    let foot = base.lerp_to_gamma(BLACK, 0.48);
    [
        (0., base.lerp_to_gamma(EDGE, 0.085)),
        (0.06, base.lerp_to_gamma(EDGE, 0.035)),
        (0.22, base),
        (0.97, foot),
        (1., foot.lerp_to_gamma(BLACK, 0.4)),
    ]
}

/// Which two stops surround `t`, and how far it is between them.
fn between<T: Copy>(stops: &[(f32, T)], t: f32) -> (T, T, f32) {
    let i = stops
        .iter()
        .position(|s| s.0 >= t)
        .unwrap_or(stops.len() - 1)
        .max(1);
    let (a, b) = (stops[i - 1], stops[i]);
    (a.1, b.1, ((t - a.0) / (b.0 - a.0)).clamp(0., 1.))
}

/// The color `console_panel` paints at one point of `panel`.
fn console_at(panel: Rect, base: Color32, at: Pos2) -> Color32 {
    let (a, b, t) = between(
        &console_rows(base),
        (at.y - panel.top()) / panel.height().max(1.),
    );
    let (l, r, u) = between(&ACROSS, (at.x - panel.left()) / panel.width().max(1.));
    a.lerp_to_gamma(b, t).lerp_to_gamma(BLACK, l + (r - l) * u)
}

/// Moves the solid side of a fade out to a whole pixel. Clipping rounds to
/// pixels, so at 125% content can show in a column the fade only half reaches.
fn whole_pixels(p: &Painter, mut band: Rect, x: Option<Align>, y: Option<Align>) -> Rect {
    let dot = p.ctx().pixels_per_point();
    let out = |v: f32| (v * dot - 0.01).ceil() / dot;
    let back = |v: f32| (v * dot + 0.01).floor() / dot;
    match x {
        Some(Align::Max) => band.max.x = out(band.max.x),
        Some(_) => band.min.x = back(band.min.x),
        None => {}
    }
    match y {
        Some(Align::Max) => band.max.y = out(band.max.y),
        Some(_) => band.min.y = back(band.min.y),
        None => {}
    }
    band
}

/// Lets scrolled content sink into its console panel instead of ending in a
/// straight cut. `band` is solid at `edge` and clear on its other side.
pub fn console_fade(p: &Painter, panel: Rect, base: Color32, band: Rect, edge: Align, amount: f32) {
    if amount <= 0. || !band.is_positive() || !panel.is_positive() {
        return;
    }
    const STEPS: u32 = 8;
    let band = whole_pixels(p, band, None, Some(edge));
    let bend = panel.left() + ACROSS[2].0 * panel.width();
    let columns = [
        band.left(),
        bend.clamp(band.left(), band.right()),
        band.right(),
    ];
    let mut m = Mesh::default();
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let near = if edge == Align::Max { t } else { 1. - t };
        // Ease both ends so the fade has no visible start.
        let alpha = near * near * (3. - 2. * near) * amount.min(1.);
        for (j, x) in columns.into_iter().enumerate() {
            let at = pos2(x, band.top() + t * band.height());
            m.colored_vertex(at, console_at(panel, base, at).gamma_multiply(alpha));
            let n = i * 3 + j as u32;
            if i > 0 && j > 0 {
                m.add_triangle(n - 4, n - 3, n);
                m.add_triangle(n - 4, n, n - 1);
            }
        }
    }
    p.add(m);
}

/// The same for content that scrolls sideways. `band` lies against one side of
/// the content, is solid there and clear toward the middle.
pub fn console_side_fade(
    p: &Painter,
    panel: Rect,
    base: Color32,
    band: Rect,
    solid: Align,
    amount: f32,
) {
    if amount <= 0. || !band.is_positive() || !panel.is_positive() {
        return;
    }
    const STEPS: usize = 10;
    let band = whole_pixels(p, band, Some(solid), Some(Align::Min));
    // A row at each of the panel's own stops keeps the colors identical.
    let mut rows = vec![band.top(), band.bottom()];
    rows.extend(
        console_rows(base)
            .iter()
            .map(|(y, _)| panel.top() + y * panel.height())
            .filter(|y| band.y_range().contains(*y)),
    );
    rows.sort_by(f32::total_cmp);
    let mut m = Mesh::default();
    for (j, y) in rows.into_iter().enumerate() {
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let near = if solid == Align::Max { t } else { 1. - t };
            // Solid a little before the edge, so nothing bright shows on it.
            let near = (near * 1.2).min(1.);
            let alpha = near * near * (3. - 2. * near) * amount.min(1.);
            let at = pos2(band.left() + t * band.width(), y);
            m.colored_vertex(at, console_at(panel, base, at).gamma_multiply(alpha));
            let n = (j * (STEPS + 1) + i) as u32;
            let up = STEPS as u32 + 1;
            if i > 0 && j > 0 {
                m.add_triangle(n - up - 1, n - up, n);
                m.add_triangle(n - up - 1, n, n - 1);
            }
        }
    }
    p.add(m);
}

/// A shallow raised lip above a dark well. Never changes layout or hit testing.
pub fn console_panel(ui: &Ui, padding: Vec2, base: Color32) {
    let rect = ui.max_rect().expand2(padding);
    let p = ui.painter();
    if !rect.is_finite() || rect.height() < 4. {
        return;
    }
    let h = rect.height();
    let foot = base.lerp_to_gamma(BLACK, 0.48);
    let mut m = Mesh::default();
    for (i, (y, color)) in console_rows(base).into_iter().enumerate() {
        for (j, (x, shade)) in ACROSS.into_iter().enumerate() {
            let pos = pos2(rect.left() + x * rect.width(), rect.top() + y * h);
            m.colored_vertex(pos, color.lerp_to_gamma(BLACK, shade));
            let n = (4 * i + j) as u32;
            if i > 0 && j > 0 {
                m.add_triangle(n - 5, n - 4, n);
                m.add_triangle(n - 5, n, n - 1);
            }
        }
    }
    p.add(m);
    surface(p, rect.with_min_y(rect.bottom() - 2.), &[foot, BLACK]);
}

pub fn inset(p: &Painter, r: Rect, radius: f32) {
    // Continuous contours avoid a hard transition halfway down tall fields.
    for (i, a) in [78, 38, 14].into_iter().enumerate() {
        let d = i as f32;
        p.rect_stroke(
            r.shrink(d),
            (radius - d).max(0.),
            Stroke::new(1_f32, Color32::from_black_alpha(a)),
            StrokeKind::Inside,
        );
    }
}

/// Translucent controls share the keycap geometry without an opaque socket.
pub fn glass_face(p: &Painter, r: Rect, hit: &Response, fill: Color32) -> Rect {
    let down = hit.is_pointer_button_down_on();
    let face = r
        .shrink2(vec2(0., 0.75))
        .translate(vec2(0., if down { 1. } else { 0. }));
    if face.width() >= 6. && face.height() >= 6. {
        cap_mesh(p, face, 6., fill, if down { 0.25 } else { 1.25 });
    }
    face
}

/// Orthographic projection of a rounded keycap. The bevel follows the corner
/// normals, with a stationary socket and a shorter exposed wall under pressure.
pub fn raised(p: &Painter, r: Rect, radius: CornerRadius, fill: Color32, down: bool) -> Rect {
    if !p.clip_rect().intersects(r) || r.width() < 6. || r.height() < 8. || fill.a() == 0 {
        return r;
    }
    let travel = if down { 1.5 } else { 0. };
    let face = r.shrink2(vec2(0., 1.)).translate(vec2(0., travel));
    cap_mesh(p, face, radius.nw as f32, fill, 2.0 - travel);
    face
}

fn cap_mesh(p: &Painter, face: Rect, radius: f32, fill: Color32, depth: f32) {
    let radius = radius.max(3.).min(face.width().min(face.height()) * 0.5);
    let base = face.translate(vec2(0., depth));
    let shadow = Shadow {
        offset: [0, 2],
        blur: 5,
        spread: 0,
        color: Color32::from_black_alpha(84),
    };
    let glass = !fill.is_opaque();
    if glass {
        p.rect_stroke(
            base,
            radius,
            Stroke::new(1_f32, Color32::from_black_alpha(58)),
            StrokeKind::Inside,
        );
    } else {
        p.add(shadow.as_shape(base, CornerRadius::same(radius as u8)));
        p.rect_filled(base.expand(0.4), radius + 0.65, BLACK);
        p.rect_filled(base, radius, fill.lerp_to_gamma(BLACK, 0.45));
    }
    p.add(cap_top(face, radius, fill, 1. / p.pixels_per_point()));
}
fn cap_top(face: Rect, radius: f32, fill: Color32, px: f32) -> Mesh {
    let glass = !fill.is_opaque();
    let highlight = if glass {
        Color32::from_white_alpha(112)
    } else {
        FG
    };
    let shade = if glass {
        Color32::from_black_alpha(72)
    } else {
        BLACK
    };
    let mut m = Mesh::default();
    m.vertices.reserve(101);
    m.indices.reserve(504);
    let inner = face.shrink(radius);
    let center = fill.lerp_to_gamma(highlight, 0.026);
    m.colored_vertex(face.center(), center);
    for (corner, origin) in [
        inner.right_bottom(),
        inner.left_bottom(),
        inner.left_top(),
        inner.right_top(),
    ]
    .into_iter()
    .enumerate()
    {
        for step in 0..=5 {
            let angle = (corner * 5 + step) as f32 * std::f32::consts::FRAC_PI_2 / 5.;
            let normal = Vec2::angled(angle);
            let light = normal.dot(vec2(-0.32, -0.94));
            let tint = if light > 0. { highlight } else { shade };
            let edge = fill.lerp_to_gamma(tint, light.abs() * if light > 0. { 0.22 } else { 0.34 });
            let top = if corner >= 2 {
                fill.lerp_to_gamma(highlight, 0.077)
            } else {
                fill.lerp_to_gamma(shade, 0.09)
            };
            for (offset, color) in [
                (-2., top),
                (-0.8, top.lerp_to_gamma(edge, 0.52)),
                (0., edge),
                (px, Color32::TRANSPARENT),
            ] {
                m.colored_vertex(origin + normal * (radius + offset), color);
            }
        }
    }
    for i in 0..24 {
        let a = 1 + i * 4;
        let b = 1 + (i + 1) % 24 * 4;
        m.add_triangle(0, a, b);
        for j in 0..3 {
            m.add_triangle(a + j, a + j + 1, b + j);
            m.add_triangle(b + j, a + j + 1, b + j + 1);
        }
    }
    m
}

pub fn step_arrows(ui: &Ui, key: &Response, value: &mut f32, min: f32, max: f32) {
    let step = if max - min <= 20. {
        0.01
    } else if max - min <= 100. {
        0.1
    } else {
        1.
    };
    nudge(ui, key, value, min, max, step);
}

pub fn nudge(ui: &Ui, key: &Response, value: &mut f32, min: f32, max: f32, step: f32) {
    for up in [true, false] {
        let dir = if up { 1. } else { -1. };
        let center = key.rect.right_center() - vec2(10., dir * key.rect.height() / 4.);
        let area = Rect::from_center_size(center, vec2(20., key.rect.height() / 2.));
        let hit = ui.interact(area, key.id.with(up), Sense::click_and_drag());
        let enabled = if up { *value < max } else { *value > min };
        let color = if !enabled {
            DIM.gamma_multiply(0.35)
        } else if hit.hovered() || hit.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(area.shrink(1.), 4., Color32::from_white_alpha(28));
            FG
        } else {
            DIM
        };
        ui.painter().add(Shape::line(
            vec![
                center + vec2(-3., dir * 1.5),
                center - vec2(0., dir * 1.5),
                center + vec2(3., dir * 1.5),
            ],
            Stroke::new(1.8_f32, color),
        ));
        if enabled && hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *value = (*value + dir * step).clamp(min, max);
        }
    }
}

pub fn parameter_grid(
    ui: &mut Ui,
    speed: fn(f32) -> f32,
    fields: &mut [(&str, &mut f32, f32, f32)],
) {
    let gap = 10.;
    let available = ui.available_width();
    let columns = (((available + gap) / 98.) as usize).clamp(1, fields.len());
    let width = ((available + gap) / columns as f32 - gap).min(132.).floor();
    ui.add_space(2.);
    for row in fields.chunks_mut(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (name, v, min, max) in row {
                ui.allocate_ui_with_layout(
                    vec2(width, 56.),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 4.;
                        let (label, _) = ui.allocate_exact_size(vec2(width, 16.), Sense::hover());
                        centered_text(ui.painter(), label.center(), name, bold(12.), DIM);
                        ui.spacing_mut().interact_size = vec2(width, 34.);
                        let hit = ui.add(number_key(
                            DragValue::new(*v)
                                .range(*min..=*max)
                                .speed(speed(*max - *min))
                                .max_decimals(3),
                        ));
                        if !hit.has_focus() && max > min {
                            step_arrows(ui, &hit, v, *min, *max);
                            let rail = Rect::from_min_size(
                                hit.rect.left_bottom() + vec2(9., -6.),
                                vec2(width - 30., 2.),
                            );
                            let end = rail.left()
                                + rail.width() * remap_clamp(**v, *min..=*max, 0.0..=1.);
                            ui.painter()
                                .rect_filled(rail, 1., Color32::from_black_alpha(104));
                            ui.painter().rect_filled(
                                rail.with_max_x(end),
                                1.,
                                if hit.hovered() {
                                    MINT
                                } else {
                                    Color32::from_gray(166)
                                },
                            );
                        }
                    },
                );
            }
        });
    }
    ui.add_space(3.);
}
/// Keep native drag, text entry and keyboard behavior on a recessed numeric key.
pub fn number_key(value: DragValue<'_>) -> impl Widget + '_ {
    numeric_face(value, 0.)
}

pub fn stepped_key(value: DragValue<'_>) -> impl Widget + '_ {
    numeric_face(value, 20.)
}

fn numeric_face(value: DragValue<'_>, end: f32) -> impl Widget + '_ {
    move |ui: &mut Ui| {
        let p = ui.painter().clone();
        let layer = p.add(Shape::Noop);
        let hit = ui
            .scope(|ui| {
                ui.spacing_mut().button_padding.x += end / 2.;
                // Keep the native hit padding but let the key paint its own surface.
                ui.visuals_mut().button_frame = true;
                let widgets = &mut ui.visuals_mut().widgets;
                for state in [
                    &mut widgets.inactive,
                    &mut widgets.hovered,
                    &mut widgets.active,
                ] {
                    state.weak_bg_fill = Color32::TRANSPARENT;
                    state.bg_stroke = Stroke::NONE;
                }
                ui.add(value)
            })
            .inner;
        if !hit.has_focus() && ui.is_rect_visible(hit.rect) {
            let pressed = hit.is_pointer_button_down_on();
            let face = hit.rect.shrink2(vec2(0., 1.));
            // Align visible ink without moving the text editor or its caret.
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(ui.layer_id());
                for i in layer.0 + 1..list.next_idx().0 {
                    list.mutate_shape(eframe::egui::layers::ShapeIdx(i), |entry| {
                        if let Shape::Text(t) = &mut entry.shape {
                            t.pos = ink_origin(
                                &t.galley,
                                face.center() - vec2(end / 2., 0.),
                                Align::Center,
                            );
                        }
                    });
                }
            });
            let base = face.translate(vec2(0., if pressed { 0.5 } else { 2. }));
            let glass = super::in_popup(ui);
            let fill = if glass {
                Color32::from_white_alpha(if hit.hovered() { 45 } else { 27 })
            } else if hit.hovered() {
                RAISED.lerp_to_gamma(FG, 0.09)
            } else {
                RAISED
            };
            p.set(
                layer,
                Shape::Vec(vec![
                    Shape::rect_filled(
                        base,
                        5.,
                        if glass {
                            Color32::from_black_alpha(58)
                        } else {
                            BLACK
                        },
                    ),
                    Shape::mesh(cap_top(face, 5., fill, 1. / p.pixels_per_point())),
                ]),
            );
        }
        if hit.has_focus() {
            hit
        } else {
            hit.on_hover_cursor(CursorIcon::ResizeHorizontal)
        }
    }
}

fn rim(p: &Painter, r: Rect, c: Color32) {
    p.rect_stroke(r, 0., Stroke::new(1.0_f32, c), StrokeKind::Inside);
}
pub fn led(p: &Painter, r: Rect, c: Color32) {
    if !p.clip_rect().intersects(r) {
        return;
    }
    p.rect_filled(r.expand(2.), 1., c.gamma_multiply(0.08));
    p.rect_filled(r.expand(1.), 0., c.gamma_multiply(0.22));
    p.rect_filled(r, 0., c);
}

pub fn key_face(p: &Painter, r: Rect, hit: &Response, base: Color32, latched: bool) -> Rect {
    if hit.clicked() {
        crate::studio::press_sound(&hit.ctx);
    }
    let pressed = hit.is_pointer_button_down_on();
    let travel = if pressed {
        1.5
    } else if latched {
        0.5
    } else {
        0.
    };
    let color = if pressed {
        base.lerp_to_gamma(BLACK, 0.15)
    } else if hit.hovered() {
        base.lerp_to_gamma(FG, 0.1)
    } else {
        base
    };
    let radius = if r.height() < 25. { 4. } else { 6. };
    let face = r.shrink2(vec2(0.7, 1.5)).translate(vec2(0., travel));
    if p.clip_rect().intersects(r) {
        let depth = if pressed {
            0.25
        } else if latched {
            1.
        } else {
            1.8
        };
        cap_mesh(p, face, radius, color, depth * 1.1);
        if hit.has_focus() {
            p.rect_stroke(
                r.expand(1.),
                radius + 1.,
                Stroke::new(1.0_f32, FG),
                StrokeKind::Inside,
            );
        }
    }
    face
}

pub fn latch(ui: &mut Ui, id: Id, r: Rect, key: &str, on: bool, color: Color32) -> Response {
    let mut hit = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if hit.clicked() {
        hit.mark_changed();
    }
    let active = on ^ hit.clicked();
    let p = ui.painter();
    let hint = match key {
        "M" => "Mute",
        "S" => "Solo",
        _ => "Channel effects",
    };
    let base = if active {
        RAISED.lerp_to_gamma(color, 0.18)
    } else {
        RAISED
    };
    let face = key_face(p, r, &hit, base, active);
    let ink = if active {
        text_on(color, base)
    } else if hit.hovered() || hit.has_focus() {
        FG
    } else {
        DIM
    };
    centered_text(p, face.center(), key, bold(12.), ink);
    hit.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), active, called(hint))
    });
    hit.on_hover_text(hint)
}

// A convex metal face with a narrow specular highlight and a dark lower bevel.
fn disc(p: &Painter, c: Pos2, r: f32, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.vertices.reserve(34);
    m.indices.reserve(96);
    m.colored_vertex(c, top.lerp_to_gamma(bottom, 0.53));
    for i in 0..=32 {
        let a = Vec2::angled(i as f32 * std::f32::consts::TAU / 32.);
        let t = (0.5 + 0.48 * a.y + 0.09 * a.x).clamp(0., 1.);
        m.colored_vertex(c + a * r, top.lerp_to_gamma(bottom, t));
        if i > 0 {
            m.add_triangle(0, i, i + 1);
        }
    }
    p.add(m);
}

/// Mechanical slide switch for settings. Clicking the label or dragging the
/// thumb changes the state. The short travel animation follows the actual value.
/// Pass AMBER for a switch that silences or bypasses something. Every other
/// switch turns on in mint, and a mark on the thumb says so without color.
pub fn switch<'a>(on: &'a mut bool, name: &'a str, accent: Color32) -> impl Widget + 'a {
    let accent = if accent == AMBER { AMBER } else { MINT };
    move |ui: &mut Ui| {
        let galley = ui
            .painter()
            .layout_no_wrap(name.to_owned(), FontId::proportional(13.), FG);
        const SLOT: f32 = 31.;
        let width = if name.is_empty() {
            SLOT
        } else {
            SLOT + 8. + galley.size().x
        };
        let (r, mut hit) = ui.allocate_exact_size(vec2(width, 23.), Sense::click_and_drag());
        let scale = ui.painter().pixels_per_point();
        let mid = (r.center().y * scale).round() / scale;
        let slot = Rect::from_center_size(pos2(r.left() + SLOT * 0.5, mid), vec2(SLOT, 15.));
        let desired = if let Some(v) = super::switch_menu(&hit, *on) {
            v
        } else if hit.dragged_by(PointerButton::Primary) {
            hit.interact_pointer_pos()
                .is_some_and(|pos| pos.x > slot.center().x)
        } else {
            *on ^ hit.clicked()
        };
        if desired != *on {
            *on = desired;
            crate::studio::toggle_sound(ui.ctx(), desired);
            hit.mark_changed();
        }
        hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, name));
        let t = ui.ctx().animate_bool_with_time(hit.id, *on, 0.09);
        let p = ui.painter();
        p.rect_filled(slot.translate(vec2(0., 1.)), 7., EDGE);
        p.rect_filled(slot, 7., BLACK);
        let inner = slot.shrink(2.);
        p.rect_filled(inner, 6., PANEL.lerp_to_gamma(RAISED, 0.66));
        if t > 0.01 {
            let end = pos2(inner.left() + inner.width() * t, inner.bottom());
            p.rect_filled(
                Rect::from_min_max(inner.min, end),
                6.,
                accent.gamma_multiply(t),
            );
        }
        let pos = slot.left_center() + vec2(8. + 15. * t, 0.);
        p.circle_filled(pos + vec2(0., 1.), 7., BLACK);
        disc(p, pos, 6.3, Color32::WHITE, ALLOY);
        p.circle_stroke(
            pos,
            6.,
            Stroke::new(0.8_f32, if hit.hovered() { FG } else { ALLOY }),
        );
        if *on {
            line(p, pos - vec2(0., 3.), pos + vec2(0., 3.), EDGE);
        }
        p.galley(
            ink_origin(&galley, pos2(r.left() + 39., slot.center().y), Align::Min),
            galley,
            FG,
        );
        if hit.has_focus() {
            rim(p, slot.expand(1.), accent);
        }
        hit.on_hover_cursor(CursorIcon::PointingHand)
    }
}

/// The edge of an empty box, clear enough to find on every panel and popup.
pub(crate) const BOX_EDGE: Color32 = Color32::from_gray(134);

/// A box to tick, for menus and lists where several choices can be on.
/// Lasting settings in a dialog use a [`switch`].
pub fn tick(ui: &mut Ui, on: &mut bool, name: impl Into<WidgetText>) -> Response {
    let plain = ui.visuals().widgets.inactive.bg_stroke;
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1_f32, BOX_EDGE);
    let hit = ui.checkbox(on, name.into());
    ui.visuals_mut().widgets.inactive.bg_stroke = plain;
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn rotary(p: &Painter, c: Pos2, r: f32, norm: f32, col: Color32, drag: bool) {
    let at = |t: f32, len: f32| c + Vec2::angled(2.32 + 4.78 * t) * len;
    let arc = |to: f32, width: f32, color: Color32| {
        if to > 0. {
            p.add(Shape::line(
                (0..=36).map(|i| at(to * i as f32 / 36., r)).collect(),
                Stroke::new(width, color),
            ));
        }
    };
    arc(1., 4., BLACK);
    arc(1., 2.3, EDGE);
    arc(norm, 5., col.gamma_multiply(0.16));
    arc(norm, 2.4, col);
    for i in 0..=10 {
        let t = i as f32 / 10.;
        line(
            p,
            at(t, r + 2.5),
            at(t, r + if i % 5 == 0 { 5. } else { 3.8 }),
            if t <= norm { col } else { ALLOY },
        );
    }
    let a = r - 3.1;
    // A visible lower rim under the dial keeps its pointer on the same axis as the ticks.
    p.circle_filled(c + vec2(0., 3.), a + 1.4, Color32::from_black_alpha(100));
    p.circle_filled(c + vec2(0., 2.), a + 0.7, BLACK);
    p.circle_stroke(c + vec2(0., 1.8), a, Stroke::new(1.1_f32, EDGE));
    disc(p, c, a, Color32::from_gray(158), BLACK);
    // Fine knurling on the rim, with an unbroken bevel around the face.
    for i in 0..36 {
        let dir = Vec2::angled(std::f32::consts::TAU * i as f32 / 36.);
        line(
            p,
            c + dir * (a - 1.9),
            c + dir * a,
            BLACK.gamma_multiply(0.7),
        );
    }
    disc(p, c, a - 1.9, BLACK, EDGE);
    disc(
        p,
        c,
        a - 2.8,
        if drag {
            Color32::from_gray(126)
        } else {
            Color32::from_gray(90)
        },
        Color32::from_gray(27),
    );
    let ray = [at(norm, (a * 0.30).max(1.)), at(norm, a - 0.5)];
    p.line_segment(ray, Stroke::new(4.0_f32, BLACK));
    p.line_segment(ray, Stroke::new(2.1_f32, col.lerp_to_gamma(FG, 0.35)));
    p.circle_filled(at(norm, r), 2., col);
}

pub fn fader_cap(p: &Painter, center: Pos2, active: bool, col: Color32) {
    // The illuminated index, not the lower rim, marks the current dB value.
    let r = Rect::from_center_size(center, vec2(29., 19.));
    let alloy = if active {
        ALLOY.lerp_to_gamma(FG, 0.28)
    } else {
        ALLOY
    };
    cap_mesh(p, r, 3.5, alloy, 2.);
    for offset in [-6., -4., 4., 6.] {
        let mid = center + vec2(0., offset);
        let groove = Rect::from_center_size(mid, vec2(20., 0.85));
        p.rect_filled(
            groove.translate(vec2(0., 0.85)),
            0.4,
            Color32::from_white_alpha(95),
        );
        p.rect_filled(groove, 0.4, Color32::from_black_alpha(120));
    }
    p.rect_filled(Rect::from_center_size(center, vec2(28., 4.)), 1., BLACK);
    led(p, Rect::from_center_size(center, vec2(26., 1.8)), col);
}

/// Relative dragging from the cap keeps the grab offset. Clicking the slot
/// jumps to that position. Shift scales travel for fine control.
pub fn travel(
    hit: &Response,
    position: f32,
    origin: f32,
    span: f32,
    vertical: bool,
    zero: f32,
) -> f32 {
    let next = travel_position(hit, position, origin, span, vertical, zero);
    crate::studio::dial_sound(hit, position, next);
    next
}
fn travel_position(
    hit: &Response,
    position: f32,
    origin: f32,
    span: f32,
    vertical: bool,
    zero: f32,
) -> f32 {
    let axis = |v: Pos2| if vertical { v.y } else { v.x };
    let fine = hit.ctx.input(|i| i.modifiers.shift);
    if hit.has_focus() {
        let (plus, minus) = if vertical {
            (Key::ArrowDown, Key::ArrowUp)
        } else {
            (Key::ArrowRight, Key::ArrowLeft)
        };
        let delta = hit
            .ctx
            .input(|i| i.key_pressed(plus) as i8 - i.key_pressed(minus) as i8);
        if delta != 0 {
            return (position + delta as f32 * if fine { 0.001 } else { 0.01 }).clamp(0., 1.);
        }
    }
    let on_cap = |t: f32| ((t - position) * span).abs() <= if vertical { 10. } else { 6. };
    let direct = |pos| ((axis(pos) - origin) / span).clamp(0., 1.);
    if hit.double_clicked() {
        return zero;
    }
    if hit.clicked()
        && let Some(pointer) = hit.interact_pointer_pos()
    {
        let t = direct(pointer);
        return if on_cap(t) {
            position
        } else if !fine && ((t - zero) * span).abs() < 1.6 {
            zero
        } else {
            t
        };
    }
    if hit.dragged_by(PointerButton::Primary) {
        let id = hit.id.with("grip");
        let start = hit
            .ctx
            .input(|i| i.pointer.press_origin())
            .map_or(position, direct);
        let value = if hit.drag_started() {
            if fine || on_cap(start) {
                position
            } else {
                start
            }
        } else {
            hit.ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(position)
        };
        // The pointer can move several pixels before egui promotes a click to a drag.
        let delta = if hit.drag_started() {
            hit.ctx.input(|i| {
                i.pointer
                    .press_origin()
                    .zip(i.pointer.interact_pos())
                    .map_or(0., |(a, b)| axis(b) - axis(a))
            })
        } else if vertical {
            hit.drag_delta().y
        } else {
            hit.drag_delta().x
        };
        let next = (value + delta / span * if fine { 0.15 } else { 1. }).clamp(0., 1.);
        hit.ctx.data_mut(|d| d.insert_temp(id, next));
        if !fine && ((next - zero) * span).abs() < 1.6 {
            return zero;
        }
        return next;
    }
    position
}
pub fn slider_thumb(p: &Painter, r: Rect, t: f32, col: Color32, active: bool, bipolar: bool) {
    let y = r.center().y;
    let x = r.left() + r.width() * t;
    let slot = Rect::from_center_size(r.center(), vec2(r.width() + 5., 6.));
    p.rect_filled(slot.translate(vec2(0., 1.)), 1., EDGE);
    p.rect_filled(slot, 1., BLACK);
    let from = if bipolar { r.center().x } else { r.left() };
    if (x - from).abs() > 0.5 {
        led(
            p,
            Rect::from_min_max(pos2(from.min(x), y - 1.), pos2(from.max(x), y + 1.)),
            col,
        );
    }
    let cap = Rect::from_center_size(pos2(x, y), vec2(12., 14.));
    cap_mesh(
        p,
        cap,
        3.,
        if active {
            ALLOY.lerp_to_gamma(FG, 0.3)
        } else {
            ALLOY
        },
        1.5,
    );
    p.rect_filled(
        Rect::from_center_size(cap.center(), vec2(3., 12.)),
        0.,
        BASE,
    );
    line(p, pos2(x, y - 5.), pos2(x, y + 5.), col);
}
pub fn velocity_slider(ui: &mut Ui, value: &mut f32, col: Color32) {
    let (r, hit) = ui.allocate_exact_size(vec2(106., 23.), Sense::click_and_drag());
    let lane = r.shrink2(vec2(7., 0.));
    super::value_menu(&hit, value, 0.0..=1., 0.76);
    *value = travel(&hit, *value, lane.left(), lane.width(), false, 0.76);
    slider_thumb(
        ui.painter(),
        lane,
        *value,
        col,
        hit.hovered() || hit.dragged(),
        false,
    );
    hit.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text(format!(
            "Velocity {} · Shift for fine control",
            crate::units::velocity(*value)
        ))
        .named("Velocity");
}
