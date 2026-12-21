//! Align painted button labels to visible glyph bounds.

use eframe::egui::*;

pub(crate) fn glass_menu(ui: &Ui) -> Frame {
    Frame::popup(ui.style())
        .fill(ui.visuals().window_fill)
        .inner_margin(6)
        .corner_radius(11.)
        .stroke(Stroke::new(1_f32, Color32::from_white_alpha(38)))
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

/// Keep egui's button layout and interaction, but paint the ink instead of
/// aligning the font's line box (which includes leading and side bearings).
pub struct InkButton {
    layout: AtomLayout<'static>,
    min_size: Vec2,
    fill: Option<Color32>,
    branded: bool,
    stroke: Option<Stroke>,
    radius: Option<CornerRadius>,
    frame: Option<bool>,
    frame_when_inactive: bool,
    selected: Option<bool>,
    small: bool,
    dropdown: bool,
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
            stroke: None,
            radius: None,
            frame: None,
            selected: None,
            small: false,
            dropdown: false,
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
    pub fn branded(mut self) -> Self {
        self.branded = true;
        self
    }
    pub fn fill(mut self, fill: impl Into<Color32>) -> Self {
        self.fill = Some(fill.into());
        self
    }
    pub fn stroke(mut self, stroke: impl Into<Stroke>) -> Self {
        self.stroke = Some(stroke.into());
        self.frame(true)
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
        let layout = self
            .layout
            .frame(Frame::new().inner_margin(padding))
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
            let p = ui.painter();
            let v = ui
                .style()
                .interact_selectable(hit, self.selected.unwrap_or(false));
            if framed
                && (self.frame_when_inactive
                    || hit.hovered()
                    || hit.has_focus()
                    || hit.is_pointer_button_down_on())
            {
                if self.branded {
                    super::brand_face(
                        p,
                        hit.rect,
                        5.,
                        false,
                        if hit.is_pointer_button_down_on() {
                            0.
                        } else if hit.hovered() {
                            0.3
                        } else {
                            0.14
                        },
                    );
                    if hit.has_focus() {
                        p.rect_stroke(
                            hit.rect,
                            5.,
                            Stroke::new(1_f32, super::FG),
                            StrokeKind::Inside,
                        );
                    }
                } else {
                    p.rect(
                        hit.rect.expand(v.expansion),
                        self.radius.unwrap_or(v.corner_radius),
                        self.fill.unwrap_or(v.weak_bg_fill),
                        self.stroke.unwrap_or(v.bg_stroke),
                        StrokeKind::Inside,
                    );
                }
            }
            let content = hit.rect.shrink2(padding);
            let row = trailing.is_some()
                || (ui.layout().horizontal_justify()
                    && ui.layout().horizontal_align() == Align::Min);
            let origin = if row {
                ink_origin(label, content.left_center(), Align::Min)
            } else {
                let offset = if self.dropdown {
                    (GAP + CHEVRON) * 0.5
                } else {
                    0.
                };
                ink_origin(label, content.center() - vec2(offset, 0.), Align::Center)
            };
            p.galley(origin, label.clone(), v.text_color());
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
        layout.response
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
                        let hit = ui.add(InkButton::selectable(false, "Model").right_text("Audio"));
                        let content = hit.rect.shrink2(ui.spacing().button_padding);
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
