//! Shared buttons, tabs, text fields and painter helpers.

use super::*;

/// The main action of a dialog or panel. Everything beside it is a plain key.
/// The gradient belongs to Play and Record alone.
pub fn primary(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        InkButton::new(RichText::new(label).size(13.).strong().color(BASE))
            .fill(ACCENT)
            .corner_radius(5.),
    )
}

/// The raised, outlined face of the choice in force.
pub fn chosen_face(p: &Painter, r: Rect, hit: &Response) -> Rect {
    let face = raised(
        p,
        r,
        CornerRadius::same(5),
        RAISED.lerp_to_gamma(FG, 0.12),
        hit.is_pointer_button_down_on(),
    );
    p.rect_stroke(face, 5., Stroke::new(1_f32, ACCENT), StrokeKind::Inside);
    face
}

/// A short row of mutually exclusive choices with a persistent selected face.
pub fn choice_key(ui: &mut Ui, name: &str, active: bool) -> Response {
    let label = RichText::new(name).font(bold(13.)).color(FG);
    ui.add(
        InkButton::selectable(active, label)
            .frame_when_inactive(true)
            .chosen(active)
            .min_size(vec2(46., 28.)),
    )
}

/// Choices that belong to one setting, joined in one well so they read as a group.
pub fn segments<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, choices: &[(T, &str)]) -> bool {
    let old = *value;
    let well = Frame::new()
        .fill(BASE)
        .stroke(Stroke::new(1_f32, BORDER))
        .corner_radius(6.);
    well.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            for &(choice, name) in choices {
                ui.ink_selectable_value(value, choice, name);
            }
        });
    });
    *value != old
}

pub fn tab(ui: &mut Ui, label: &str, active: bool) -> Response {
    let ink = if active { FG } else { DIM };
    let text = ui.painter().layout_no_wrap(label.into(), bold(13.), ink);
    let width = text.size().x + 2. * ui.spacing().button_padding.x;
    let (r, hit) = ui.allocate_exact_size(vec2(width, 27.), Sense::click());
    let p = ui.painter();
    let face = if active {
        raised(
            p,
            r,
            CornerRadius::same(5),
            RAISED.lerp_to_gamma(FG, 0.055),
            hit.is_pointer_button_down_on(),
        )
    } else {
        quiet_face(p, r, &hit, false)
    };
    let origin = ink_origin(&text, face.center(), Align::Center);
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
/// Keep the real editor response and keyboard navigation, including inside popups.
pub fn input_box(edit: TextEdit<'_>, search: bool) -> impl Widget + '_ {
    move |ui: &mut Ui| {
        let p = ui.painter().clone();
        let bg = p.add(Shape::Noop);
        let margin = Margin {
            left: if search { 32 } else { 9 },
            right: 9,
            top: if search { 6 } else { 3 },
            bottom: if search { 9 } else { 6 },
        };
        let hit = ui.add(
            edit.frame(false)
                .margin(margin)
                .vertical_align(Align::Center),
        );
        field_surface(&p, hit.rect, &hit);
        if search {
            search_icon(&p, hit.rect);
        }
        p.set(bg, Shape::rect_filled(hit.rect, 7., field_fill(ui)));
        hit
    }
}

pub fn in_popup(ui: &Ui) -> bool {
    ui.stack().iter().any(|s| {
        matches!(
            s.kind(),
            Some(UiKind::Popup | UiKind::Menu | UiKind::Window | UiKind::Modal)
        )
    })
}

pub fn field_fill(ui: &Ui) -> Color32 {
    if in_popup(ui) { FIELD_FILL } else { FIELD }
}

pub const FIELD_FILL: Color32 = Color32::from_rgba_premultiplied(6, 6, 6, 72);

pub fn field_surface(p: &Painter, r: Rect, hit: &Response) {
    inset(p, r, 7.);
    let edge = if hit.has_focus() {
        Color32::from_gray(172)
    } else if hit.hovered() {
        Color32::from_gray(104)
    } else {
        BORDER
    };
    p.rect_stroke(
        r,
        7.,
        Stroke::new(1_f32, edge.gamma_multiply(0.8)),
        StrokeKind::Inside,
    );
}

pub fn search_icon(p: &Painter, r: Rect) {
    super::icon(p, r.left_center() + vec2(17., 0.), super::Icon::Search, DIM);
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
    // Keep the editor and its caret on the same baseline as the resting text.
    // The margins stay the same in both states, so the field never resizes.
    let mut margin = Margin::symmetric(7, 4);
    let sample = ui.painter().layout_no_wrap("H".into(), font.clone(), FG);
    let drop = ink_origin(&sample, Pos2::ZERO, Align::Min).y + sample.rect.center().y;
    let shift = (drop * 2.).round().clamp(-6., 6.) as i8;
    margin.top += shift - shift / 2;
    margin.bottom -= shift / 2;
    if editing && align == Align::Center && !value.is_empty() {
        let g = ui.painter().layout_no_wrap(value.clone(), font.clone(), FG);
        if g.mesh_bounds.is_positive() && g.size().x <= width {
            let offset = g.rect.center().x - g.mesh_bounds.center().x;
            let dx = offset.round().clamp(-3., 3.) as i8;
            margin.left += dx;
            margin.right -= dx;
        }
    }
    let bg = ui.painter().add(Shape::Noop);
    let response = ui
        .scope(|ui| {
            if !editing {
                ui.set_opacity(0.);
            }
            ui.add(
                TextEdit::singleline(value)
                    .frame(false)
                    .id(id)
                    .desired_width(width)
                    .char_limit(limit)
                    .text_color(FG)
                    .horizontal_align(align)
                    .vertical_align(Align::Center)
                    .font(font.clone())
                    .margin(margin),
            )
        })
        .inner;
    ui.painter()
        .set(bg, Shape::rect_filled(response.rect, 7., field_fill(ui)));
    if !editing {
        let p = ui.painter();
        let face = response.rect;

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
    field_surface(ui.painter(), response.rect, &response);
    response
}
