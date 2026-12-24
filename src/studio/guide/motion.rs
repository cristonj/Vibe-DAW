//! Scrolling and zooming to a target: a quarter of a second, as little as it
//! takes, and over at the first click, key or turn of the wheel.
use super::*;
use crate::studio::{ZOOM_MAX, ZOOM_MIN};

const MOVE: f64 = 0.26;
/// Further than this many windows, the view pulls back on the way.
const FAR: f32 = 2.;
const FAR_MOVE: f64 = 0.42;
/// Room kept beside a target that was out of view.
const MARGIN: f32 = 0.08;

#[derive(Clone, Copy)]
struct Start {
    at: f64,
    zoom: f32,
    offset: f32,
    to_zoom: f32,
    to_offset: f32,
    far: bool,
}
/// The arrangement and the automation lane under it, which scroll as one.
#[derive(Clone)]
pub(crate) struct Glide {
    range: Option<(f32, f32)>,
    fill: bool,
    track: Option<usize>,
    /// The exact view to return to.
    back: Option<(f32, f32, f32)>,
    start: Option<Start>,
    top: Option<(f64, f32, f32)>,
    /// Which way has arrived.
    across: bool,
    down: bool,
}
impl Glide {
    pub(super) fn to(range: Option<(f32, f32)>, fill: bool, track: Option<usize>) -> Self {
        Self {
            across: range.is_none(),
            down: track.is_none(),
            range,
            fill,
            track,
            back: None,
            start: None,
            top: None,
        }
    }
    pub(super) fn back(v: &View) -> Self {
        Self {
            back: Some((v.zoom, v.offset, v.top)),
            across: false,
            down: false,
            ..Self::to(None, false, None)
        }
    }
}
/// The piano roll. Beats count from the start of the clip.
#[derive(Clone)]
pub(crate) struct NoteGlide {
    beats: (f32, f32),
    pitches: (u8, u8),
    start: Option<(f64, Vec2, Vec2)>,
}
impl NoteGlide {
    pub(super) fn to(beats: (f32, f32), pitches: (u8, u8)) -> Self {
        Self {
            beats,
            pitches,
            start: None,
        }
    }
}

/// The least scrolling that shows `a..b`, or no scrolling when it shows already.
fn least(offset: f32, room: f32, (a, b): (f32, f32), end: f32) -> f32 {
    let margin = (room * MARGIN).min((room - (b - a)).max(0.) * 0.5);
    let to = if a < offset || b - a > room {
        a - margin
    } else if b > offset + room {
        b + margin - room
    } else {
        offset
    };
    to.clamp(0., (end - room).max(0.))
}
/// Where the way there is now, and whether that is the end.
fn along(now: f64, at: f64, length: f64) -> (f32, bool) {
    let t = if length <= 0. {
        1.
    } else {
        (now - at) / length
    };
    (glide(t as f32), t >= 1.)
}

impl Studio {
    /// Moves the timeline for this frame. True while it does.
    pub(crate) fn glide_timeline(&mut self, ctx: &Context, width: f32) -> bool {
        let Some(mut g) = self.guide.glide.take() else {
            return false;
        };
        if g.across {
            self.guide.glide = Some(g);
            return false;
        }
        let (left, ppb, whole) = self.arrangement_scale(width);
        let room = (width - left).max(1.);
        let now = ctx.input(|i| i.time);
        let start = *g.start.get_or_insert_with(|| {
            let (zoom, offset) = (self.zoom, self.lane.offset);
            let (to_zoom, to_offset) = if let Some((zoom, offset, _)) = g.back {
                (zoom, offset)
            } else {
                let (a, b) = g.range.unwrap_or_default();
                let fits = (b - a) * ppb <= room;
                if g.fill || !fits {
                    let to = zoom * room * 0.9 / ((b - a).max(0.01) * ppb);
                    let to = to.clamp(ZOOM_MIN, ZOOM_MAX);
                    let scale = ppb * to / zoom;
                    (to, ((a + b) * 0.5 * scale - room * 0.5).max(0.))
                } else {
                    (zoom, least(offset, room, (a * ppb, b * ppb), whole - left))
                }
            };
            let way = (to_offset / to_zoom - offset / zoom).abs() * zoom;
            Start {
                at: now,
                zoom,
                offset,
                to_zoom,
                to_offset,
                far: way > FAR * room,
            }
        });
        let length = match (ctx.style().animation_time > 0., start.far) {
            (false, _) => 0.,
            (_, true) => FAR_MOVE,
            _ => MOVE,
        };
        let (t, done) = along(now, start.at, length);
        if done {
            self.zoom = start.to_zoom;
            self.lane.offset = start.to_offset;
            g.across = true;
        } else {
            let unit = ppb / self.zoom;
            let mut zoom = start.zoom * (start.to_zoom / start.zoom).powf(t);
            if start.far {
                // Pull back a little, travel, and land.
                zoom *= 1. - 0.3 * (std::f32::consts::PI * t).sin();
            }
            let zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
            let middle = |offset: f32, zoom: f32| (offset + room * 0.5) / (unit * zoom);
            let from = middle(start.offset, start.zoom);
            let to = middle(start.to_offset, start.to_zoom);
            self.zoom = zoom;
            self.lane.offset = ((from + (to - from) * t) * unit * zoom - room * 0.5).max(0.);
            ctx.request_repaint();
        }
        self.guide.glide = Some(g);
        true
    }
    /// The scroll position of the tracks for this frame, while it is moving.
    pub(crate) fn glide_rows(
        &mut self,
        ctx: &Context,
        now_at: f32,
        view: f32,
        content: f32,
        row: impl Fn(usize) -> Option<(f32, f32)>,
    ) -> Option<f32> {
        self.guide.top = now_at;
        let g = self.guide.glide.as_mut()?;
        if g.down {
            if g.across {
                self.guide.glide = None;
            }
            return None;
        }
        let now = ctx.input(|i| i.time);
        let (at, from, to) = *g.top.get_or_insert_with(|| {
            let to = match (g.back, g.track.and_then(row)) {
                (Some((_, _, top)), _) => top.clamp(0., (content - view).max(0.)),
                (None, Some(ends)) => least(now_at, view, ends, content),
                (None, None) => now_at,
            };
            (now, now_at, to)
        });
        let moving = ctx.style().animation_time > 0. && (from - to).abs() > 0.5;
        let (t, done) = along(now, at, if moving { MOVE } else { 0. });
        if done {
            g.down = true;
            return (from != to).then_some(to);
        }
        ctx.request_repaint();
        Some(from + (to - from) * t)
    }
    /// The scroll position of the piano roll for this frame, while it is moving.
    pub(crate) fn glide_notes(
        &mut self,
        ctx: &Context,
        from: Vec2,
        view: Vec2,
        content: Vec2,
        ppb: f32,
        lane: impl Fn(u8) -> Rangef,
    ) -> Option<Vec2> {
        let g = self.guide.notes.as_mut()?;
        let now = ctx.input(|i| i.time);
        let (at, from, to) = *g.start.get_or_insert_with(|| {
            let (a, b) = g.beats;
            let (low, high) = g.pitches;
            let (high, low) = (lane(high), lane(low));
            let ends = (high.min.min(low.min), high.max.max(low.max));
            let to = vec2(
                least(from.x, view.x, (a * ppb, b * ppb), content.x),
                least(from.y, view.y, ends, content.y),
            );
            (now, from, to)
        });
        let length = if ctx.style().animation_time > 0. {
            MOVE
        } else {
            0.
        };
        let (t, done) = along(now, at, length);
        if done {
            self.guide.notes = None;
        } else {
            ctx.request_repaint();
        }
        Some(from + (to - from) * t)
    }
}

#[test]
fn a_move_scrolls_no_more_than_it_has_to() {
    // In view already, a little to the right, far to the left, and too wide.
    assert_eq!(least(100., 400., (150., 300.), 2000.), 100.);
    assert_eq!(least(100., 400., (450., 600.), 2000.), 232.);
    assert_eq!(least(900., 400., (50., 90.), 2000.), 18.);
    assert_eq!(least(0., 400., (700., 1500.), 2000.), 700.);
    assert_eq!(least(100., 400., (1950., 2000.), 2000.), 1600.);
}
