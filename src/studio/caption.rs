//! The transport and title bar share a single row. Pass only unused space
//! through to the window manager, never the editable title or transport.
use super::*;

pub(super) struct Caption {
    pub content: Rect,
    bar: Rect,
    width: f32,
    enabled: bool,
}

impl Caption {
    pub fn new(ui: &Ui, integrated: bool) -> Self {
        let window = ui.ctx().screen_rect();
        let bar = ui
            .max_rect()
            .with_min_x(window.left())
            .with_max_x(window.right());
        let enabled = integrated && !ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let mut content = ui.max_rect();
        let mut width = 0.;
        if enabled {
            if cfg!(target_os = "macos") {
                content.min.x = bar.left() + 82.;
            } else {
                width = ((bar.width() - 1000.) / 12. + 36.).clamp(36., 46.);
                content.max.x = bar.right() - 3. * width - 9.;
            }
        }
        Self {
            content,
            bar,
            width,
            enabled,
        }
    }

    fn button(&self, index: usize) -> Rect {
        Rect::from_min_size(
            pos2(
                self.bar.right() - (3 - index) as f32 * self.width,
                self.bar.top(),
            ),
            vec2(self.width, self.bar.height()),
        )
    }

    pub fn show(&self, ui: &mut Ui, studio: &mut Studio, left_gap: Rect, right_gap: Rect) {
        if self.controls(ui, studio.integrated_header, left_gap, right_gap)
            && !studio.recording.open
            && studio.pending.is_none()
        {
            studio.queue(Action::Close);
        }
    }

    pub fn controls(
        &self,
        ui: &mut Ui,
        _integrated: bool,
        left_gap: Rect,
        right_gap: Rect,
    ) -> bool {
        if !self.enabled {
            #[cfg(windows)]
            if _integrated {
                windows_frame::update(ui.ctx(), &[], Rect::NOTHING);
            }
            return false;
        }
        let free = self.bar.with_max_x(self.button(0).left());
        let areas = [
            free.with_max_y(free.top() + 9.),
            free.with_min_y(free.bottom() - 9.),
            left_gap,
            right_gap,
        ];
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        #[cfg(windows)]
        let (native_hover, native_pressed) =
            windows_frame::update(ui.ctx(), &areas, self.button(1));
        #[cfg(not(windows))]
        let (native_hover, native_pressed) = {
            drag(ui, areas, maximized, self.button(0).union(self.button(2)));
            (false, false)
        };
        if self.width == 0. {
            return false;
        }

        let p = ui.painter_at(self.bar);
        let divider = self.button(0).left_center();
        p.vline(
            divider.x,
            divider.y - 10. ..=divider.y + 10.,
            Stroke::new(1.0_f32, BORDER),
        );
        for (i, label) in [
            "Minimize",
            if maximized { "Restore" } else { "Maximize" },
            "Close",
        ]
        .into_iter()
        .enumerate()
        {
            let rect = self.button(i);
            let hit = ui.interact(rect, ui.id().with(("window", i)), Sense::click());
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
            let hot = hit.hovered() || hit.has_focus() || (i == 1 && native_hover);
            if hot {
                let fill = if i == 2 {
                    Color32::from_rgb(211, 29, 60)
                } else {
                    RAISED
                };
                p.rect_filled(
                    rect,
                    0.,
                    if hit.is_pointer_button_down_on() || (i == 1 && native_pressed && native_hover)
                    {
                        fill.gamma_multiply(0.76)
                    } else {
                        fill
                    },
                );
            }
            glyph(&p, rect.center(), i, maximized, if hot { FG } else { DIM });
            if hit.on_hover_text(label).clicked() {
                match i {
                    0 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                    1 => ui
                        .ctx()
                        .send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
                    _ => return true,
                }
            }
        }
        false
    }
}

fn glyph(p: &Painter, at: Pos2, index: usize, maximized: bool, ink: Color32) {
    let px = p.pixels_per_point();
    let stroke = Stroke::new((px * 1.12).round().max(1.) / px, ink);
    let half = (5. * px).round() / px;
    let square = Rect::from_center_size(at, Vec2::splat(half * 2.));
    match index {
        0 => {
            p.hline(square.x_range(), at.y, stroke);
        }
        1 => {
            let mut front = square;
            if maximized {
                let offset = (2. * px).round() / px;
                front.min.y += offset;
                front.max.x -= offset;
                p.rect_stroke(
                    front.translate(vec2(offset, -offset)),
                    1.,
                    stroke,
                    StrokeKind::Inside,
                );
                // Only the exposed edges of the back square are visible.
                p.rect_filled(front, 0., PANEL);
            }
            p.rect_stroke(front, 1., stroke, StrokeKind::Inside);
        }
        _ => {
            p.line_segment([square.left_top(), square.right_bottom()], stroke);
            p.line_segment([square.left_bottom(), square.right_top()], stroke);
        }
    }
}

#[cfg(not(windows))]
fn drag(ui: &mut Ui, mut areas: [Rect; 4], maximized: bool, _buttons: Rect) {
    if cfg!(target_os = "linux") && !maximized {
        // The edge above it resizes the window.
        areas[0].min.y += EDGE;
    }
    for (i, rect) in areas.into_iter().enumerate() {
        if !rect.is_positive() {
            continue;
        }
        let hit = ui.interact(
            rect,
            ui.id().with(("drag-window", i)),
            Sense::click_and_drag(),
        );
        if hit.double_clicked() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        } else if hit.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }
    #[cfg(target_os = "linux")]
    if !maximized {
        resize_edges(ui.ctx(), _buttons);
    }
}

/// How far inside the window its edges can be dragged.
#[cfg(not(windows))]
const EDGE: f32 = 5.;

#[cfg(target_os = "linux")]
fn resize_edges(ctx: &Context, buttons: Rect) {
    use ResizeDirection::*;
    let bounds = ctx.screen_rect();
    // Without the system's frame a dark window has no visible end.
    ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("window edge")))
        .rect_stroke(bounds, 0., Stroke::new(1_f32, BORDER), StrokeKind::Inside);
    let Some(pos) = ctx.pointer_hover_pos() else {
        return;
    };
    // Close and its neighbors reach the corner, and a menu can lie over an edge.
    if buttons.contains(pos)
        || ctx
            .layer_id_at(pos)
            .is_some_and(|layer| layer.order != Order::Background)
    {
        return;
    }
    let side = |p: f32, lo: f32, hi: f32| {
        if p < lo + EDGE {
            -1
        } else if p > hi - EDGE {
            1
        } else {
            0
        }
    };
    let (dir, cursor) = match (
        side(pos.x, bounds.left(), bounds.right()),
        side(pos.y, bounds.top(), bounds.bottom()),
    ) {
        (-1, -1) => (NorthWest, CursorIcon::ResizeNwSe),
        (-1, 1) => (SouthWest, CursorIcon::ResizeNeSw),
        (1, -1) => (NorthEast, CursorIcon::ResizeNeSw),
        (1, 1) => (SouthEast, CursorIcon::ResizeNwSe),
        (-1, _) => (West, CursorIcon::ResizeHorizontal),
        (1, _) => (East, CursorIcon::ResizeHorizontal),
        (_, -1) => (North, CursorIcon::ResizeVertical),
        (_, 1) => (South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}
