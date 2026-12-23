//! Shared horizontal zoom. Keep the playhead fixed when visible, otherwise
//! preserve the viewport center. Never pan past the first beat.
use super::*;

pub(super) fn anchored(offset: f32, width: f32, playhead: f32, ratio: f32) -> f32 {
    let anchor = if (offset..offset + width).contains(&playhead) {
        playhead
    } else {
        offset + width * 0.5
    };
    (offset + anchor * (ratio - 1.)).max(0.)
}

/// The offset that keeps one spot of the content still. `at` is measured from
/// the left or top of the view.
pub(crate) fn under(offset: f32, at: f32, ratio: f32) -> f32 {
    ((offset + at) * ratio - at).max(0.)
}

/// Ctrl+wheel or a pinch, and Alt+wheel, over one timeline.
pub(crate) struct Wheel {
    pub x: f32,
    pub y: f32,
    pub at: Vec2,
}
/// Takes the wheel before a scroll area can. None when it did not turn here.
/// `at` is measured from the corner of the area.
pub(crate) fn wheel(ui: &Ui, area: Rect) -> Option<Wheel> {
    let at = ui.input(|i| i.pointer.hover_pos())?;
    if !ui.rect_contains_pointer(area) || Popup::is_any_open(ui.ctx()) {
        return None;
    }
    let (x, y) = ui.input_mut(|i| {
        let y = if i.modifiers.alt {
            std::mem::take(&mut i.smooth_scroll_delta).y
        } else {
            0.
        };
        (i.zoom_delta(), (y / 200.).exp())
    });
    (x != 1. || y != 1.).then(|| Wheel {
        x,
        y,
        at: at - area.min,
    })
}

/// How a timeline stood last frame.
#[derive(Clone, Copy, Default)]
struct Page {
    offset: f32,
    room: f32,
    content: f32,
    /// The view moves with the song.
    locked: bool,
    /// The playhead was right of the middle.
    ahead: bool,
    playing: bool,
}

impl Studio {
    /// Holds the playhead in the middle of the view while the song plays, except
    /// where the view would run past either end. Scrolling away lets go until the
    /// playhead is back in the middle or playback starts again.
    /// `head` is None while the playhead is not on this timeline at all.
    pub(super) fn follow(
        &self,
        ui: &Ui,
        id: Id,
        offset: f32,
        room: f32,
        content: f32,
        head: Option<f32>,
    ) -> Option<f32> {
        // Keep still under a drag on this timeline, but not under one elsewhere.
        let area = ui.clip_rect();
        if ui.input(|i| {
            i.pointer.any_down() && i.pointer.press_origin().is_none_or(|p| area.contains(p))
        }) {
            return None;
        }
        let last: Page = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        // Zooming and resizing move the view too. Only scrolling lets go.
        let resized = (content - last.content).abs() > 0.5 || (room - last.room).abs() > 0.5;
        let scrolled = !resized && (offset - last.offset).abs() >= 1.;
        let ahead = head.map_or(last.ahead, |x| x > offset + room * 0.5);
        let locked = !last.playing || last.locked && !scrolled || ahead != last.ahead;
        let to = head
            .filter(|_| self.follow && self.playing && locked && content > room)
            .map(|x| (x - room * 0.5).clamp(0., content - room));
        let page = Page {
            offset: to.unwrap_or(offset),
            room,
            content,
            locked,
            ahead: match (head, to) {
                (Some(x), Some(to)) => x > to + room * 0.5,
                _ => ahead,
            },
            playing: self.playing,
        };
        ui.data_mut(|d| d.insert_temp(id, page));
        to
    }

    pub(crate) fn timeline_zoom(&mut self, ui: &mut Ui, width: f32) {
        let mut zoom = self.zoom;
        zoom_controls(ui, &mut zoom, ZOOM_MIN, self.fit_zoom(width));
        self.zoom_timeline(width, zoom, None);
    }
    /// The zoom that shows the whole song.
    fn fit_zoom(&self, width: f32) -> f32 {
        let (left, ppb, _) = self.arrangement_scale(width);
        self.zoom * (width - left).max(1.) / (self.timeline_beats() * ppb)
    }
    pub(crate) fn zoom_to_fit(&mut self, width: f32) {
        self.zoom = self.fit_zoom(width).clamp(ZOOM_MIN, ZOOM_MAX);
        self.lane.offset = 0.;
    }
    /// Shows a stretch of the song with a little room on both sides.
    pub(super) fn zoom_to(&mut self, width: f32, (a, b): (f32, f32)) {
        let (left, ppb, _) = self.arrangement_scale(width);
        let room = (width - left).max(1.);
        let zoom = self.zoom * room * 0.9 / ((b - a).max(0.01) * ppb);
        self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let (_, ppb, _) = self.arrangement_scale(width);
        self.lane.offset = ((a + b) * 0.5 * ppb - room * 0.5).max(0.);
    }
    /// `at` keeps the spot under the pointer still, instead of the playhead.
    pub(crate) fn zoom_timeline(&mut self, width: f32, zoom: f32, at: Option<f32>) {
        let (left, ppb, _) = self.arrangement_scale(width);
        let old = self.zoom;
        self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        if old != self.zoom {
            let ratio = self.zoom / old;
            self.lane.offset = match at {
                Some(at) => under(self.lane.offset, at, ratio),
                None => {
                    let room = (width - left).max(1.);
                    anchored(self.lane.offset, room, self.beat * ppb, ratio)
                }
            };
        }
    }
    /// The selected bars, or the picked clips.
    pub(crate) fn zoom_to_selection(&mut self) {
        let clips = self.target_clips();
        let spans = clips.iter().filter_map(|&(i, j)| {
            let c = self.project.tracks.get(i)?.clips.get(j)?;
            Some((c.start, c.end()))
        });
        let clips = spans.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        match self.selected_range.or(clips) {
            Some(range) => self.zoom_range = Some(range),
            None => self.status = "Select clips or bars to zoom to".into(),
        }
    }
}

/// `min` is also the zoom that shows the whole clip.
pub(super) fn clip_zoom(ui: &mut Ui, zoom: &mut f32, min: f32) {
    ui.allocate_ui_with_layout(
        vec2(ZOOM_WIDTH, 30.),
        Layout::right_to_left(Align::Center),
        |ui| zoom_controls(ui, zoom, min, min),
    );
}

const ZOOM_READOUT: f32 = 54.;
const ZOOM_GAP: f32 = 2.;
pub(super) const ZOOM_WIDTH: f32 = 2. * (30. + ZOOM_GAP) + ZOOM_READOUT;

fn zoom_controls(ui: &mut Ui, zoom: &mut f32, min: f32, fit: f32) {
    let gap = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = ZOOM_GAP;
    let more = control(ui, Icon::ZoomIn, "", "Zoom in", RAISED, FG);
    let (r, hit) = ui.allocate_exact_size(vec2(ZOOM_READOUT, 30.), Sense::click_and_drag());
    ui.spacing_mut().item_spacing.x = gap;
    let less = control(ui, Icon::ZoomOut, "", "Zoom out", RAISED, FG);
    if more.clicked() || less.clicked() {
        *zoom = (*zoom * if more.clicked() { 1.4 } else { 1. / 1.4 }).clamp(min, ZOOM_MAX);
    } else if hit.clicked() {
        *zoom = fit.clamp(min, ZOOM_MAX);
    } else if hit.dragged() {
        let speed = if ui.input(|i| i.modifiers.shift) {
            480.
        } else {
            96.
        };
        *zoom = (*zoom * (hit.drag_delta().x / speed).exp2()).clamp(min, ZOOM_MAX);
    }
    let p = ui.painter();
    let face = key_face(p, r, &hit, RAISED, false);
    let text = format!("{:.0}%", *zoom * 100.);
    hit.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), format!("Zoom {text}"))
    });
    let g = p.layout_no_wrap(text, bold(13.), FG);
    p.galley(ink_origin(&g, face.center(), Align::Center), g, FG);
    hit.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to zoom · Click to fit · Ctrl+wheel over the timeline");
}

#[test]
fn the_beat_under_the_pointer_stays_there() {
    for (offset, at, ratio) in [(120., 300., 1.4), (900., 10., 0.8), (0., 40., 2.)] {
        let content = offset + at;
        let after = under(offset, at, ratio);
        assert!((content * ratio - after - at).abs() < 1e-3);
    }
    assert_eq!(under(5., 300., 0.5), 0., "never before the first beat");
}
