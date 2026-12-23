//! Middle-click scrolling, as in a browser. Click and move away from the mark,
//! or hold and drag. It works on the events before any panel sees them, so
//! every view that scrolls with the wheel scrolls this way in both directions.
use super::*;

/// No movement this close to the mark.
const REST: f32 = 10.;

struct Mark {
    at: Pos2,
    pointer: Pos2,
    /// The button is still down since the press that began this.
    held: bool,
    time: f64,
}
#[derive(Default)]
pub(crate) struct Autoscroll {
    mark: Option<Mark>,
    /// The click that ended it does nothing else, so its release is dropped too.
    drop: Option<PointerButton>,
}
/// Points per second for a distance from the mark.
fn speed(d: f32) -> f32 {
    let past = (d.abs() - REST).max(0.);
    (past * 6. + past * past * 0.03).min(6000.) * d.signum()
}
impl Autoscroll {
    pub(crate) fn input(&mut self, raw: &mut RawInput) {
        let now = raw.time.unwrap_or_default();
        let mut events = Vec::with_capacity(raw.events.len());
        for e in raw.events.drain(..) {
            if let Event::PointerButton {
                button,
                pressed: false,
                ..
            } = e
                && self.drop == Some(button)
            {
                self.drop = None;
                continue;
            }
            let Some(m) = &mut self.mark else {
                match e {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Middle,
                        pressed: true,
                        ..
                    } => {
                        self.mark = Some(Mark {
                            at: pos,
                            pointer: pos,
                            held: true,
                            time: now,
                        });
                        // Panels scroll when the pointer rests over them.
                        events.push(Event::PointerMoved(pos));
                    }
                    e => events.push(e),
                }
                continue;
            };
            let stop = match &e {
                Event::PointerMoved(pos) => {
                    m.pointer = *pos;
                    continue;
                }
                Event::PointerButton {
                    button: PointerButton::Middle,
                    pressed: false,
                    ..
                } => {
                    let dragged = m.held && m.pointer.distance(m.at) > REST;
                    m.held = false;
                    if !dragged {
                        continue;
                    }
                    true
                }
                Event::PointerButton {
                    button,
                    pressed: true,
                    ..
                } => {
                    self.drop = Some(*button);
                    true
                }
                Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    ..
                } => true,
                Event::PointerGone | Event::MouseWheel { .. } | Event::WindowFocused(false) => {
                    let pointer = m.pointer;
                    self.mark = None;
                    events.push(Event::PointerMoved(pointer));
                    events.push(e);
                    continue;
                }
                _ => {
                    events.push(e);
                    continue;
                }
            };
            if stop {
                events.push(Event::PointerMoved(m.pointer));
                self.mark = None;
            }
        }
        if let Some(m) = &mut self.mark {
            let dt = (now - m.time).clamp(0., 0.05) as f32;
            m.time = now;
            let d = m.pointer - m.at;
            let delta = -vec2(speed(d.x), speed(d.y)) * dt;
            if delta != Vec2::ZERO {
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        raw.events = events;
    }

    pub(crate) fn paint(&self, ctx: &Context) {
        let Some(m) = &self.mark else { return };
        ctx.request_repaint();
        ctx.set_cursor_icon(CursorIcon::AllScroll);
        let layer = LayerId::new(Order::Tooltip, Id::new("autoscroll"));
        let p = ctx.layer_painter(layer);
        p.circle(m.at, 15., PANEL, Stroke::new(1_f32, BORDER));
        p.circle_filled(m.at, 1.8, FG);
        let d = m.pointer - m.at;
        for way in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
            let on = d.dot(way) > REST;
            let side = way.rot90() * 3.2;
            let base = m.at + way * 7.;
            p.add(Shape::convex_polygon(
                vec![base + side, m.at + way * 11., base - side],
                if on { FG } else { DIM },
                Stroke::NONE,
            ));
        }
    }
}

#[test]
fn a_middle_click_scrolls_both_ways_until_the_next_click() {
    let ctx = Context::default();
    let mut auto = Autoscroll::default();
    let mut offset = Vec2::ZERO;
    let mut clicks = 0;
    let mut time = 0.;
    let mut frame = |events: Vec<Event>| {
        time += 0.02;
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 400.))),
            time: Some(time),
            events,
            ..Default::default()
        };
        auto.input(&mut raw);
        let _ = ctx.run(raw, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let out = ScrollArea::both().show(ui, |ui| {
                    let size = vec2(3000., 3000.);
                    let (_, hit) = ui.allocate_exact_size(size, Sense::click());
                    clicks += usize::from(hit.clicked());
                });
                offset = out.state.offset;
            });
        });
        (offset, clicks)
    };
    let button = |button, pressed| Event::PointerButton {
        pos: pos2(200., 200.),
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(vec![Event::PointerMoved(pos2(200., 200.))]);
    frame(vec![button(PointerButton::Middle, true)]);
    frame(vec![button(PointerButton::Middle, false)]);
    assert_eq!(frame(vec![]).0, Vec2::ZERO);
    // The pointer may leave the panel. It keeps scrolling the same one.
    frame(vec![Event::PointerMoved(pos2(300., 900.))]);
    for _ in 0..10 {
        frame(vec![]);
    }
    let (far, _) = frame(vec![]);
    assert!(far.x > 50. && far.y > far.x, "{far:?}");
    frame(vec![button(PointerButton::Primary, true)]);
    frame(vec![button(PointerButton::Primary, false)]);
    for _ in 0..20 {
        frame(vec![]);
    }
    let (rest, clicks) = frame(vec![]);
    assert_eq!(frame(vec![]).0, rest);
    assert_eq!(clicks, 0, "the click that ends it reached the page");
}
