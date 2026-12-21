//! Align painted button labels to visible glyph bounds.

use eframe::egui::*;

pub(crate) fn glass_menu(ui: &Ui) -> Frame {
    Frame::popup(ui.style())
        .fill(ui.visuals().window_fill)
        .inner_margin(6)
        .corner_radius(11.)
        .stroke(Stroke::new(1_f32, Color32::from_white_alpha(38)))
}

pub(super) fn glass_highlight(hit: &Response, selected: bool) -> Option<Color32> {
    let alpha = if hit.is_pointer_button_down_on() {
        42
    } else if hit.hovered() || hit.has_focus() {
        26
    } else if selected {
        17
    } else {
        return None;
    };
    Some(Color32::from_white_alpha(alpha))
}

/// Position the visible glyphs at a vertical midline and a horizontal anchor.
pub fn ink_origin(g: &Galley, at: Pos2, align: Align) -> Pos2 {
    let bounds = if g.mesh_bounds.is_positive() {
        g.mesh_bounds
    } else {
        g.rect
    };
    at - Align2([align, Align::Center])
        .pos_in_rect(&bounds)
        .to_vec2()
}

/// Center the same cap-height and descender sample for every label in a row.
/// Individual words keep their horizontal ink bounds and share one baseline.
pub(crate) fn row_origin(p: &Painter, g: &Galley, at: Pos2) -> Pos2 {
    let mut pos = ink_origin(g, at, Align::Center);
    if let Some(section) = g.job.sections.first()
        && g.rows.len() == 1
    {
        let sample = p.layout_no_wrap("Ag".into(), section.format.font_id.clone(), Color32::WHITE);
        pos.y = ink_origin(&sample, at, Align::Center).y;
    }
    pos
}

/// Keep egui's button layout and interaction, but paint the ink instead of
/// aligning the font's line box (which includes leading and side bearings).
pub struct InkButton {
    layout: AtomLayout<'static>,
    min_size: Vec2,
    fill: Option<Color32>,
    branded: bool,
    leading: Option<(super::Icon, Color32)>,
    symbol: Option<super::Icon>,
    radius: Option<CornerRadius>,
    frame: Option<bool>,
    frame_when_inactive: bool,
    selected: Option<bool>,
    small: bool,
    dropdown: bool,
    baseline: bool,
}

impl InkButton {
    pub fn new(text: impl Into<WidgetText>) -> Self {
        let text: WidgetText = text.into();
        Self {
            layout: AtomLayout::new(text)
                .sense(Sense::click())
                .fallback_font(TextStyle::Button),
            frame_when_inactive: true,
            min_size: Vec2::ZERO,
            fill: None,
            branded: false,
            leading: None,
            symbol: None,
            radius: None,
            frame: None,
            selected: None,
            small: false,
            dropdown: false,
            baseline: false,
        }
    }
    pub fn selectable(selected: bool, text: impl Into<WidgetText>) -> Self {
        Self {
            selected: Some(selected),
            ..Self::new(text)
        }
        .frame(true)
        .frame_when_inactive(selected)
    }
    pub fn more() -> Self {
        Self {
            symbol: Some(super::Icon::More),
            ..Self::new("…")
        }
    }
    pub fn leading(mut self, icon: super::Icon, color: Color32) -> Self {
        self.leading = Some((icon, color));
        self
    }
    pub fn on_baseline(mut self) -> Self {
        self.baseline = true;
        self
    }
    pub fn branded(mut self) -> Self {
        self.branded = true;
        self
    }
    pub fn fill(mut self, fill: impl Into<Color32>) -> Self {
        self.fill = Some(fill.into());
        self
    }
    pub fn frame(mut self, frame: bool) -> Self {
        self.frame = Some(frame);
        self
    }
    pub fn frame_when_inactive(mut self, show: bool) -> Self {
        self.frame_when_inactive = show;
        self
    }
    pub fn corner_radius(mut self, radius: impl Into<CornerRadius>) -> Self {
        self.radius = Some(radius.into());
        self
    }
    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn truncate(mut self) -> Self {
        self.layout = self.layout.wrap_mode(TextWrapMode::Truncate);
        self
    }
    pub fn wrap(mut self) -> Self {
        self.layout = self.layout.wrap_mode(TextWrapMode::Wrap);
        self
    }
    pub fn right_text(mut self, text: impl Into<WidgetText>) -> Self {
        let text: WidgetText = text.into();
        self.layout.push_right(Atom::grow());
        self.layout.push_right(text);
        self
    }
    pub fn dropdown(mut self) -> Self {
        self.dropdown = true;
        self
    }
}

impl Widget for InkButton {
    fn ui(mut self, ui: &mut Ui) -> Response {
        let framed = self.frame.unwrap_or(ui.visuals().button_frame);
        let mut padding = if framed {
            ui.spacing().button_padding
        } else {
            Vec2::ZERO
        };
        let menu = containers::menu::is_in_menu(ui);
        if menu
            || (ui.layout().horizontal_justify() && ui.layout().horizontal_align() == Align::Min)
        {
            padding.x = padding.x.max(9.);
        }
        if self.small {
            padding.y = 0.;
        } else {
            self.min_size.y = self.min_size.y.max(ui.spacing().interact_size.y);
        }
        const CHEVRON: f32 = 8.;
        const GAP: f32 = 7.;
        if self.dropdown {
            self.layout = self.layout.gap(GAP);
            self.layout
                .push_right(Atom::custom(Id::NULL, vec2(CHEVRON, 4.)));
        }
        let leading_width = if menu { 25 } else { 22 };
        let mut margin = Margin::from(padding);
        if self.leading.is_some() {
            margin.left += leading_width;
        }
        let layout = self
            .layout
            .frame(Frame::new().inner_margin(margin))
            .min_size(self.min_size)
            .allocate(ui);
        let hit = &layout.response;
        let (label, trailing) = {
            let mut texts = layout.iter_texts();
            (texts.next().expect("button label"), texts.next())
        };
        hit.widget_info(|| match self.selected {
            Some(on) => {
                WidgetInfo::selected(WidgetType::SelectableLabel, hit.enabled(), on, label.text())
            }
            None => WidgetInfo::labeled(WidgetType::Button, hit.enabled(), label.text()),
        });
        if ui.is_rect_visible(hit.rect) {
            let mut painter = ui.painter().clone();
            if super::in_popup(ui) {
                painter.multiply_opacity(0.96);
            }
            let p = &painter;
            let v = ui
                .style()
                .interact_selectable(hit, self.selected.unwrap_or(false));
            let mut face = hit.rect;
            if framed
                && (self.frame_when_inactive
                    || hit.hovered()
                    || hit.has_focus()
                    || hit.is_pointer_button_down_on())
            {
                if menu && self.fill.is_none() {
                    if let Some(fill) = glass_highlight(hit, self.selected.unwrap_or(false)) {
                        face = super::glass_face(p, hit.rect, hit, fill);
                    }
                } else if self.branded {
                    face = super::brand_key(p, hit, hit.rect, 5.);
                    if hit.has_focus() {
                        p.rect_stroke(
                            hit.rect,
                            5.,
                            Stroke::new(1_f32, super::FG),
                            StrokeKind::Inside,
                        );
                    }
                } else if self.fill.is_none()
                    && !v.weak_bg_fill.is_opaque()
                    && v.weak_bg_fill.a() > 0
                {
                    face = super::glass_face(p, hit.rect, hit, v.weak_bg_fill);
                } else if self.frame_when_inactive
                    && self.fill.unwrap_or(v.weak_bg_fill).is_opaque()
                    && hit.rect.height() >= 20.
                    && self.fill != Some(Color32::TRANSPARENT)
                {
                    face = super::raised(
                        p,
                        hit.rect,
                        self.radius.unwrap_or(v.corner_radius),
                        self.fill.unwrap_or(v.weak_bg_fill),
                        hit.is_pointer_button_down_on(),
                    );
                    if hit.has_focus() {
                        p.rect_stroke(
                            hit.rect,
                            v.corner_radius,
                            Stroke::new(1_f32, super::ACCENT),
                            StrokeKind::Inside,
                        );
                    }
                } else {
                    p.rect(
                        hit.rect.expand(v.expansion),
                        self.radius.unwrap_or(v.corner_radius),
                        self.fill.unwrap_or(v.weak_bg_fill),
                        v.bg_stroke,
                        StrokeKind::Inside,
                    );
                }
            }
            let mut content = face.shrink2(padding);
            let row = trailing.is_some()
                || (ui.layout().horizontal_justify()
                    && ui.layout().horizontal_align() == Align::Min);
            // Center the visible group on the moving face, excluding the sidewall.
            // A justified menu still shares one icon and text column across rows.
            if let Some((glyph, ink)) = self.leading {
                let group = leading_width as f32
                    + label.mesh_bounds.width().max(0.)
                    + if self.dropdown { GAP + CHEVRON } else { 0. };
                if !row && group < content.width() {
                    content =
                        Rect::from_center_size(content.center(), vec2(group, content.height()));
                }
                let icon = super::icons::paint(p, content.left_center() + vec2(9., 0.), glyph, ink);
                if row {
                    content = content.translate(vec2(0., icon.center().y - content.center().y));
                }
                content.min.x += leading_width as f32;
            }
            let origin = if row && self.leading.is_some() {
                // Center the body of the letters on the pixel-snapped icon.
                // A descender in “image” shouldn't lift the whole menu label.
                let mut at = content.left_center();
                if let [line] = label.rows.as_slice()
                    && let Some(glyph) = line.glyphs.first()
                {
                    let descent = label.mesh_bounds.bottom() - (line.pos.y + glyph.pos.y);
                    at.y += descent.max(0.) * 0.33;
                }
                ink_origin(label, at, Align::Min)
            } else if row {
                ink_origin(label, content.left_center(), Align::Min)
            } else if self.baseline {
                row_origin(p, label, content.center())
            } else {
                let offset = if self.dropdown {
                    (GAP + CHEVRON) * 0.5
                } else {
                    0.
                };
                ink_origin(label, content.center() - vec2(offset, 0.), Align::Center)
            };
            if let Some(symbol) = self.symbol {
                super::icon(p, face.center(), symbol, v.text_color());
            } else {
                p.galley(origin, label.clone(), v.text_color());
            }
            if let Some(right) = trailing {
                p.galley(
                    ink_origin(right, content.right_center(), Align::Max),
                    right.clone(),
                    v.text_color(),
                );
            } else if self.dropdown {
                let x = if row {
                    content.right() - CHEVRON * 0.5
                } else {
                    content.center().x + (label.mesh_bounds.width().max(0.) + GAP) * 0.5
                };
                let c = pos2(x, content.center().y);
                p.add(Shape::line(
                    vec![c - vec2(4., 2.), c + vec2(0., 2.), c + vec2(4., -2.)],
                    Stroke::new(1.4_f32, v.text_color()),
                ));
            }
        }
        layout.response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

pub trait InkUi {
    fn ink_button(&mut self, label: impl Into<WidgetText>) -> Response;
    fn ink_small_button(&mut self, label: impl Into<WidgetText>) -> Response;
    fn ink_selectable(&mut self, on: bool, label: impl Into<WidgetText>) -> Response;
    fn ink_selectable_value<T: PartialEq>(
        &mut self,
        value: &mut T,
        choice: T,
        label: impl Into<WidgetText>,
    ) -> Response;
    fn ink_menu_button(&mut self, label: impl Into<WidgetText>, content: impl FnOnce(&mut Ui));
}

impl InkUi for Ui {
    fn ink_button(&mut self, label: impl Into<WidgetText>) -> Response {
        self.add(InkButton::new(label))
    }
    fn ink_small_button(&mut self, label: impl Into<WidgetText>) -> Response {
        self.add(InkButton::new(label).small())
    }
    fn ink_selectable(&mut self, on: bool, label: impl Into<WidgetText>) -> Response {
        self.add(InkButton::selectable(on, label))
    }
    fn ink_selectable_value<T: PartialEq>(
        &mut self,
        value: &mut T,
        choice: T,
        label: impl Into<WidgetText>,
    ) -> Response {
        let mut hit = self.ink_selectable(*value == choice, label);
        if hit.clicked() && *value != choice {
            *value = choice;
            hit.mark_changed();
        }
        hit
    }
    fn ink_menu_button(&mut self, label: impl Into<WidgetText>, content: impl FnOnce(&mut Ui)) {
        let frame = glass_menu(self);
        Popup::menu(&self.ink_button(label))
            .frame(frame)
            .show(content);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_travels_with_the_keycap() {
        let ctx = Context::default();
        crate::skin::theme(&ctx);
        let mut point = Pos2::ZERO;
        for pressed in [false, true] {
            let events = if pressed {
                vec![
                    Event::PointerMoved(point),
                    Event::PointerButton {
                        pos: point,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]
            } else {
                vec![]
            };
            let output = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        point = ui.ink_button("Samples").rect.center();
                    });
                },
            );
            let y = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) => Some(t.pos.y + t.galley.mesh_bounds.center().y),
                    _ => None,
                })
                .unwrap();
            let expected = point.y + if pressed { 1.5 } else { 0. };
            assert!(
                (y - expected).abs() < 0.01,
                "pressed={pressed} y={y} expected={expected}"
            );
        }
    }

    #[test]
    fn icon_and_label_move_together_on_wide_and_disabled_keys() {
        use crate::skin::{FG, Icon};
        for scale in [1., 1.25, 1.5, 2.] {
            for (enabled, brand) in [(true, false), (true, true), (false, false)] {
                let ctx = Context::default();
                crate::skin::theme(&ctx);
                let mut center = Pos2::ZERO;
                for down in [false, true] {
                    let mut input = RawInput::default();
                    input
                        .viewports
                        .get_mut(&ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(scale);
                    if down {
                        input.events = vec![
                            Event::PointerMoved(center),
                            Event::PointerButton {
                                pos: center,
                                button: PointerButton::Primary,
                                pressed: true,
                                modifiers: Modifiers::NONE,
                            },
                        ];
                    }
                    let out = ctx.run(input, |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            let button = InkButton::new("Clear recents")
                                .leading(Icon::Plus, FG)
                                .min_size(vec2(190., 32.));
                            center = ui
                                .add_enabled(enabled, if brand { button.branded() } else { button })
                                .rect
                                .center();
                        });
                    });
                    let text = out
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            Shape::Text(t) => Some(t.galley.mesh_bounds.translate(t.pos.to_vec2())),
                            _ => None,
                        })
                        .unwrap();
                    let icon = out
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            Shape::Mesh(m)
                                if m.texture_id != TextureId::default()
                                    && m.vertices.len() == 4 =>
                            {
                                Some(m.calc_bounds())
                            }
                            _ => None,
                        })
                        .unwrap();
                    let target = center.y + if down && enabled { 1.5 } else { 0. };
                    assert!((text.center().y - target).abs() * scale < 0.1);
                    assert!((icon.center().y - target).abs() * scale <= 0.51);
                    assert!((icon.union(text).center().x - center.x).abs() * scale <= 0.6);
                }
            }
        }
    }

    #[test]
    fn centers_visible_labels_and_preserves_menu_columns() {
        let ctx = Context::default();
        for scale in [1., 1.25, 2.] {
            ctx.set_pixels_per_point(scale);
            let mut anchors = Vec::new();
            let output = ctx.run(RawInput::default(), |ctx| {
                anchors.clear();
                CentralPanel::default().show(ctx, |ui| {
                    for button in [
                        InkButton::new("  Go to"),
                        InkButton::selectable(true, "Lyric"),
                        InkButton::new("−12").small(),
                        InkButton::new("Delete an extremely long note").truncate(),
                    ] {
                        let hit = ui.add_sized([83., 31.], button);
                        anchors.push((Align2::CENTER_CENTER, hit.rect.center()));
                    }
                    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                        ui.spacing_mut().button_padding.x = 2.;
                        let hit = ui.add(InkButton::selectable(false, "Model").right_text("Audio"));
                        let content = hit.rect.shrink2(vec2(9., 0.));
                        anchors.push((Align2::LEFT_CENTER, content.left_center()));
                        anchors.push((Align2::RIGHT_CENTER, content.right_center()));
                    });
                });
            });
            let ink = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some(t.galley.mesh_bounds.translate(t.pos.to_vec2())),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(ink.len(), anchors.len());
            for (bounds, (align, anchor)) in ink.iter().zip(anchors) {
                assert!(
                    align.pos_in_rect(bounds).distance(anchor) < 0.01,
                    "{bounds:?} at {anchor:?}"
                );
            }
        }
    }
}
