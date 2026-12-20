//! Shared buttons, tabs, text fields and painter helpers.

use super::*;

pub fn button(ui: &mut Ui, label: &str, accent: Color32) -> Response {
    ui.add(
        InkButton::new(RichText::new(label).size(13.).strong().color(BASE))
            .fill(accent)
            .corner_radius(5.),
    )
}
pub fn tab(ui: &mut Ui, label: &str, active: bool) -> Response {
    let ink = if active { FG } else { DIM };
    let text = ui.painter().layout_no_wrap(label.into(), bold(13.), ink);
    let width = text.size().x + 2. * ui.spacing().button_padding.x;
    let (r, hit) = ui.allocate_exact_size(vec2(width, 27.), Sense::click());
    let p = ui.painter();
    let face = quiet_face(p, r, &hit, active);
    // A common cap line keeps the other letters level when a tab has descenders.
    let cap = p.layout_no_wrap("H".into(), bold(13.), ink);
    let mut origin = ink_origin(&text, face.center(), Align::Center);
    origin.y = face.center().y - cap.mesh_bounds.center().y;
    p.galley(origin, text, ink);
    hit.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, label)
    });
    hit.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn frame(fill: Color32, x: i8, y: i8) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(x, y))
}
pub fn text(
    p: &Painter,
    pos: Pos2,
    align: Align2,
    label: impl ToString,
    size: f32,
    color: Color32,
) {
    let font = FontId::proportional(size);
    if align.y() == Align::Center {
        let g = p.layout_no_wrap(label.to_string(), font, color);
        p.galley(ink_origin(&g, pos, align.x()), g, color);
    } else {
        p.text(pos, align, label, font, color);
    }
}
pub fn line(p: &Painter, a: Pos2, b: Pos2, col: Color32) {
    p.line_segment([a, b], Stroke::new(1.0_f32, col));
}
pub fn label(ui: &mut Ui, s: &str) {
    let text = RichText::new(s).size(12.).color(DIM);
    if ui.layout().horizontal_justify() {
        // Menu rows stretch to the popup width. Paragraphs need a ragged right edge.
        ui.with_layout(Layout::top_down(Align::Min), |ui| ui.label(text));
    } else {
        ui.label(text);
    }
}
pub fn field(ui: &mut Ui, value: &mut String, width: f32, limit: usize) -> Response {
    aligned_field(ui, value, width, limit, Align::Min)
}

pub fn aligned_field(
    ui: &mut Ui,
    value: &mut String,
    width: f32,
    limit: usize,
    align: Align,
) -> Response {
    let font = bold(14.);
    let id = ui.next_auto_id();
    let editing = ui.memory(|m| m.has_focus(id));
    let response = ui
        .scope(|ui| {
            if !editing {
                ui.set_opacity(0.);
            }
            ui.add(
                TextEdit::singleline(value)
                    .id(id)
                    .desired_width(width)
                    .char_limit(limit)
                    .text_color(FG)
                    .horizontal_align(align)
                    .vertical_align(Align::Center)
                    .font(font.clone())
                    .margin(Margin {
                        left: 7,
                        right: 7,
                        top: 3,
                        bottom: 5,
                    }),
            )
        })
        .inner;
    if !editing {
        let p = ui.painter();
        let face = response.rect;
        p.rect_filled(face, 5., BASE);
        if !value.is_empty() {
            let mut job = text::LayoutJob::simple_singleline(value.clone(), font, FG);
            job.wrap = text::TextWrapping::truncate_at_width((face.width() - 14.).max(1.));
            let g = p.layout_job(job);
            let at = if align == Align::Center {
                face.center()
            } else {
                face.left_center() + vec2(7., 0.)
            };
            p.galley(ink_origin(&g, at, align), g, FG);
        }
    }
    ui.painter().rect_stroke(
        response.rect,
        5.,
        Stroke::new(
            1.0_f32,
            if response.hovered() || response.has_focus() {
                ACCENT
            } else {
                BORDER
            },
        ),
        StrokeKind::Inside,
    );
    response
}
