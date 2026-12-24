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
        if cfg!(target_os = "linux") && !maximized {
            // Drawn last to lie above Close. The very corner resizes the window.
            let corner = Rect::from_min_max(
                self.button(2).right_top() - vec2(5., 0.),
                self.button(2).right_top() + vec2(0., 5.),
            );
            ui.interact(
                corner,
                ui.id().with("window corner"),
                Sense::click_and_drag(),
            );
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
        // The edges around it resize the window.
        let inside = ui.ctx().screen_rect().shrink(EDGE);
        areas = areas.map(|area| area.intersect(inside));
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
            #[cfg(target_os = "linux")]
            taken(ui.ctx());
        }
    }
    #[cfg(target_os = "linux")]
    if !maximized {
        let layer = ui.layer_id();
        Edges {
            buttons: _buttons,
            layer,
        }
        .keep(ui.ctx());
    }
}

/// How far inside the window its edges can be dragged.
#[cfg(any(not(windows), test))]
const EDGE: f32 = 5.;
/// How far along an edge its corners reach.
#[cfg(any(target_os = "linux", test))]
const CORNER: f32 = 14.;

/// The edge under the pointer in a window without the system's frame.
#[cfg(any(target_os = "linux", test))]
fn edge_at(pos: Pos2, bounds: Rect, buttons: Rect) -> Option<(ResizeDirection, CursorIcon)> {
    use ResizeDirection::*;
    let side = |p: f32, lo: f32, hi: f32, reach: f32| {
        if p < lo + reach {
            -1
        } else if p > hi - reach {
            1
        } else {
            0
        }
    };
    let x = |reach| side(pos.x, bounds.left(), bounds.right(), reach);
    let y = |reach| side(pos.y, bounds.top(), bounds.bottom(), reach);
    let at = match (x(EDGE), y(EDGE)) {
        (0, 0) => return None,
        // Close and its neighbors keep all but the very corner.
        (0, _) | (_, 0) if buttons.contains(pos) => return None,
        (0, y) => (x(CORNER), y),
        (x, 0) => (x, y(CORNER)),
        corner => corner,
    };
    Some(match at {
        (-1, -1) => (NorthWest, CursorIcon::ResizeNwSe),
        (-1, 1) => (SouthWest, CursorIcon::ResizeNeSw),
        (1, -1) => (NorthEast, CursorIcon::ResizeNeSw),
        (1, 1) => (SouthEast, CursorIcon::ResizeNwSe),
        (-1, _) => (West, CursorIcon::ResizeHorizontal),
        (1, _) => (East, CursorIcon::ResizeHorizontal),
        (_, -1) => (North, CursorIcon::ResizeVertical),
        _ => (South, CursorIcon::ResizeVertical),
    })
}

/// Where a window without the system's frame can be resized. Kept from one
/// frame to the next, as a press has to be caught before the studio sees it.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy)]
struct Edges {
    buttons: Rect,
    layer: LayerId,
}
#[cfg(any(target_os = "linux", test))]
impl Edges {
    fn id() -> Id {
        Id::new("window edges")
    }
    fn keep(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(Self::id(), self));
    }
    fn at(self, ctx: &Context, pos: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
        // A menu or a window of the studio can lie over an edge.
        let covered = ctx
            .layer_id_at(pos)
            .is_some_and(|layer| layer != self.layer && layer.order != Order::Background);
        (!covered)
            .then(|| edge_at(pos, ctx.screen_rect(), self.buttons))
            .flatten()
    }
}

/// Draws the end of the window and shows which way an edge moves. Runs last, or
/// a button near the edge would put its own cursor there.
#[cfg(any(target_os = "linux", test))]
pub(super) fn show_edges(ctx: &Context) {
    let Some(edges) = ctx.data(|d| d.get_temp::<Edges>(Edges::id())) else {
        return;
    };
    // Without the system's frame a dark window has no visible end.
    ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("window edge")))
        .rect_stroke(
            ctx.screen_rect(),
            0.,
            Stroke::new(1_f32, BORDER),
            StrokeKind::Inside,
        );
    // Something on its way across the window is not after the edge.
    if !ctx.input(|i| i.pointer.any_down())
        && let Some((_, cursor)) = ctx.pointer_hover_pos().and_then(|pos| edges.at(ctx, pos))
    {
        ctx.set_cursor_icon(cursor);
    }
}

/// A press on an edge goes to the window manager and never to what is under it.
#[cfg(any(target_os = "linux", test))]
pub(super) fn grab_edges(ctx: &Context, raw: &mut RawInput) {
    let Some(edges) = ctx.data(|d| d.get_temp::<Edges>(Edges::id())) else {
        return;
    };
    // Kept again by every frame that still has them.
    ctx.data_mut(|d| d.remove::<Edges>(Edges::id()));
    // X11 can hold on to the pointer when the window is not the active one.
    if !raw.focused || ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    raw.events.retain(|event| {
        if let Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            ..
        } = event
            && let Some((direction, _)) = edges.at(ctx, *pos)
        {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            return false;
        }
        true
    });
}

#[cfg(any(target_os = "linux", test))]
const TAKEN: &str = "pointer with the window manager";

/// The window manager moves the window from here on.
#[cfg(any(target_os = "linux", test))]
fn taken(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new(TAKEN), true));
    ctx.request_repaint();
}

/// It also keeps the release that ends this. Without one the studio would think
/// that the button is still down and something is being dragged.
#[cfg(any(target_os = "linux", test))]
pub(super) fn let_go(ctx: &Context, raw: &mut RawInput) {
    if ctx
        .data_mut(|d| d.remove_temp::<bool>(Id::new(TAKEN)))
        .is_none()
    {
        return;
    }
    let pos = ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default();
    let release = Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    // What came in since then happened after it.
    raw.events.splice(0..0, [release, Event::PointerGone]);
}

#[test]
fn every_edge_resizes_and_the_buttons_keep_their_clicks() {
    use ResizeDirection::*;
    let bounds = Rect::from_min_size(Pos2::ZERO, vec2(1000., 700.));
    let buttons = Rect::from_min_max(pos2(890., 0.), pos2(1000., 60.));
    let at = |x, y| edge_at(pos2(x, y), bounds, buttons).map(|(d, _)| d);
    for (x, y, direction) in [
        (400., 1., North),
        (400., 699., South),
        (1., 300., West),
        (999., 300., East),
        (1., 1., NorthWest),
        (999., 1., NorthEast),
        (1., 699., SouthWest),
        (999., 699., SouthEast),
        // Corners reach along both edges.
        (10., 1., NorthWest),
        (1., 10., NorthWest),
        (999., 690., SouthEast),
    ] {
        assert_eq!(at(x, y), Some(direction), "{x} {y}");
    }
    for (x, y) in [
        (900., 1.),
        (985., 2.),
        (998., 30.),
        (500., 300.),
        (10., 10.),
    ] {
        assert_eq!(at(x, y), None, "{x} {y}");
    }
}

#[test]
fn a_press_on_an_edge_never_reaches_the_button_under_it() {
    let press = |y: f32| {
        let ctx = Context::default();
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(400., 300.));
        let pos = pos2(200., y);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (mut clicked, mut resized) = (false, false);
        for events in [
            vec![Event::PointerMoved(pos)],
            vec![],
            vec![button(true)],
            vec![button(false)],
            vec![],
        ] {
            let mut raw = RawInput {
                screen_rect: Some(bounds),
                events,
                ..Default::default()
            };
            grab_edges(&ctx, &mut raw);
            let out = ctx.run(raw, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let key = Rect::from_min_max(pos2(150., 270.), pos2(250., 298.));
                    clicked |= ui.interact(key, Id::new("key"), Sense::click()).clicked();
                    let (buttons, layer) = (Rect::NOTHING, ui.layer_id());
                    Edges { buttons, layer }.keep(ctx);
                });
                show_edges(ctx);
            });
            resized |= out.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::BeginResize(ResizeDirection::South));
        }
        assert!(!ctx.input(|i| i.pointer.any_down()));
        (clicked, resized)
    };
    assert_eq!(press(297.), (false, true));
    assert_eq!(press(285.), (true, false));
}

#[test]
fn moving_the_window_ends_with_the_button_up() {
    let after = |release: bool| {
        let ctx = Context::default();
        let mut hovered = false;
        let mut frame = |events: Vec<Event>, take: bool| {
            let mut raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
                events,
                ..Default::default()
            };
            if release {
                let_go(&ctx, &mut raw);
            }
            let _ = ctx.run(raw, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let bar = Rect::from_min_size(Pos2::ZERO, vec2(400., 40.));
                    ui.interact(bar, Id::new("bar"), Sense::click_and_drag());
                    let key = Rect::from_min_size(pos2(100., 100.), vec2(80., 40.));
                    hovered = ui.interact(key, Id::new("key"), Sense::click()).hovered();
                });
                if take {
                    taken(ctx);
                }
            });
        };
        let (bar, key) = (pos2(20., 20.), pos2(120., 120.));
        frame(vec![], false);
        frame(vec![Event::PointerMoved(bar)], false);
        let press = Event::PointerButton {
            pos: bar,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        frame(vec![press], false);
        // The window follows the pointer now, and nothing says when that ends.
        frame(vec![Event::PointerMoved(bar + vec2(30., 0.))], true);
        frame(vec![Event::PointerGone], false);
        frame(vec![Event::PointerMoved(key)], false);
        frame(vec![], false);
        (ctx.input(|i| i.pointer.primary_down()), hovered)
    };
    assert_eq!(after(false), (true, false), "what the system leaves behind");
    assert_eq!(after(true), (false, true));
}
