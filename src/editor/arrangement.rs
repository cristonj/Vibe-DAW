//! Track headers, timeline layout and clip interactions.

pub(crate) mod commands;
mod dragging;
mod find;
mod folders;
mod header;
mod lanes;
use super::clip::{ClipState, draw_clip};
use super::*;

impl Studio {
    pub(crate) fn arrange_edit(
        &mut self,
        f: impl FnOnce(&mut Project) -> anyhow::Result<String>,
    ) -> bool {
        let mut draft = self.project.clone();
        match f(&mut draft) {
            Ok(msg) => {
                self.project = draft;
                self.status = msg;
                self.repair_selection();
                true
            }
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }
}
const RESIZE_WIDTH: f32 = 7.;

impl Studio {
    pub(crate) fn add_track(&mut self, sound: Sound) {
        if self.project.tracks.len() >= MAX_TRACKS {
            self.status = format!("This project has reached the {MAX_TRACKS}-track limit.");
            return;
        }
        let mut t = Track::new(sound.name(), sound);
        t.clips.push(pattern(&self.project.meter, self.beat));
        self.project.tracks.push(t);
        self.select(self.project.tracks.len() - 1, Some(0));
        self.dock = Dock::Editor;
        self.ghost.roll(0., None, sound == Sound::Drums);
    }
    /// The grid for clips. It follows the editor grid until it gets its own.
    pub(crate) fn arrange_grid(&self) -> Snap {
        self.panes.arrange_grid.unwrap_or(self.snap)
    }
    // Both editors use the same horizontal clock, so a node stays directly
    // below its clip through zoom, meter changes and scrolling.
    pub(crate) fn arrangement_scale(&self, width: f32) -> (f32, f32, f32) {
        let left = self.panes.headers(width);
        let quarters = self.timeline_beats();
        let ppb = ((width - left) / quarters).max(12.) * self.zoom;
        (left, ppb, (left + quarters * ppb).max(width))
    }
    /// How far the timeline reaches, in whole bars.
    pub(crate) fn timeline_beats(&self) -> f32 {
        let visible = &self.project;
        let meter = self.transport_meter();
        let end = visible
            .tracks
            .iter()
            .map(|t| t.automation.end())
            .fold(visible.beats().max(self.project.loop_end), f32::max)
            .max(self.ghost.end());
        let last = meter
            .bar_before(end)
            .max(meter.changes().last().map_or(1, |m| m.bar))
            .max(8);
        meter.bar_end(last)
    }

    pub fn arrangement(&mut self, ui: &mut Ui) {
        let mut menu = context::Menus::default();
        let meter = self.project.meter.clone();
        lanes::windows(ui, self);
        let grid = self.arrange_grid();
        let state_id = ui.id().with("time selection");
        let mut state = ui
            .ctx()
            .data(|d| d.get_temp::<lanes::Range>(state_id))
            .unwrap_or_default();
        self.arrangement_header(ui, &meter, &mut state);
        let (left, ppb, _) = self.arrangement_scale(ui.available_width() - 10.);
        if state.lane {
            state.draw(ui, self, left, ppb);
        }
        let mut drop_track = None;
        let mut tall = None;
        let mut drop_clip = None;
        let mut moving = None;
        let lifted = self.lifted_clips(ui);
        let mut cut = None;
        let mut move_cue = None;
        let mut picked = None;
        let width = ui.available_width() - 10.;
        if let Some(by) = self.zoom_by.take() {
            if by == 0. {
                self.zoom_to_fit(width);
            } else {
                self.zoom_timeline(width, self.zoom * by, None);
            }
        }
        if let Some(range) = self.zoom_range.take() {
            self.zoom_to(width, range);
        }
        let mut turned = None;
        let gliding = self.glide_timeline(ui.ctx(), width);
        let whole = ui.max_rect().expand2(vec2(10., 9.));
        self.guide
            .area(crate::producer::places::Place::Arrangement, whole);
        {
            let area = ui.available_rect_before_wrap();
            let area = area.with_min_x(area.left() + self.panes.headers(width));
            if let Some(wheel) = zoom::wheel(ui, area) {
                if wheel.x != 1. {
                    self.zoom_timeline(width, self.zoom * wheel.x, Some(wheel.at.x));
                }
                turned = (wheel.y != 1.).then_some(wheel);
            }
        }
        let (left, ppb, w) = self.arrangement_scale(width);
        // Let row backgrounds meet the panel divider without moving beat zero
        // relative to the automation editor or the inset toolbar.
        let gutter = if self.panes.tracks_hidden { 0. } else { 10. };
        let mut bounds = ui.available_rect_before_wrap();
        bounds.min.x -= gutter;
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(bounds));
        let (left, mut w, width) = (left + gutter, w + gutter, width + gutter);
        // A clip can be carried past the end of the song. The rows keep their
        // height when that brings in a scroll bar.
        let scrolls = w > width;
        if self.drag.is_some() || DragAndDrop::has_any_payload(ui.ctx()) {
            let end = left + MAX_BEATS * ppb;
            w = w.max((self.lane.offset + width + 48.).min(end));
        }
        // The pointer while it holds something that can scroll the view.
        let mut held = None;
        // Reserve a real gutter so neither the clips nor the pinned divider
        // paint underneath the thumb. Keep both scrollbar margins symmetric.
        let bars = style::ScrollStyle {
            bar_width: 6.,
            bar_inner_margin: 2.,
            bar_outer_margin: 2.,
            ..style::ScrollStyle::solid()
        };
        let mut rail = ui.available_rect_before_wrap();
        rail.min.x += left;
        rail.max.x -= bars.allocated_width();
        let room = |bar| {
            let gap = if bar { bars.allocated_width() } else { 4. };
            ui.available_height() - gap
        };
        let height = room(w > width);
        let visible = &self.project;
        let cue_h = if visible.cues.is_empty() { 0. } else { 24. };
        let auto =
            ((room(scrolls) - 32. - cue_h) / visible.tracks.len().max(5) as f32).clamp(42., 88.);
        let mut row = self.panes.track_height.unwrap_or(auto).clamp(28., 220.);
        if let Some(wheel) = turned {
            let next = (row * wheel.y).clamp(28., 220.);
            // Keep the track under the pointer where it is.
            let at = (wheel.at.y - 31. - cue_h).max(0.);
            self.lane.reveal = Some(zoom::under(state.scroll_y, at, next / row));
            self.panes.track_height = Some(next);
            row = next;
        }
        // The last row in view is a whole one, so the divider never cuts through
        // a name. Rows give or take a few points to fill the space.
        let space = room(w > width) - 32. - cue_h;
        if visible.tracks.len() as f32 * row > space {
            row = (space / (space / row).round().max(1.)).clamp(28., 220.);
        }
        let rows = folders::Rows::new(ui.ctx(), visible, row);
        let h = height.max(32. + cue_h + rows.height);
        let previous = std::mem::replace(&mut ui.spacing_mut().scroll, bars);
        // Own secondary drags across child widgets, including clip edges and headers.
        // Wait for the click threshold so a stationary right click still opens its menu.
        let active_layer = ui.rect_contains_pointer(bounds);
        let pan = ui.input(|i| {
            let pointer = &i.pointer;
            if pointer.button_pressed(PointerButton::Secondary) {
                state.pan = pointer
                    .press_origin()
                    .filter(|p| active_layer && bounds.contains(*p));
            }
            if !pointer.secondary_down() {
                state.pan = None;
            }
            let last = state.pan?;
            if !pointer.is_decidedly_dragging() {
                return None;
            }
            let pos = pointer.interact_pos()?;
            state.pan = Some(pos);
            Some(pos - last)
        });
        if let Some((a, b)) = self.ghost.reveal() {
            let (from, room) = (self.lane.offset, width - left);
            if a * ppb < from || b * ppb > from + room {
                self.lane.offset = (a * ppb - room * 0.25).clamp(0., (w - width).max(0.));
            }
        }
        let follow_id = ui.id().with(("follow", self.active_tab_id()));
        if gliding {
            // Let go of the playhead, or it would pull the view straight back.
            self.let_go(ui, follow_id, self.lane.offset, width - left, w - left);
        } else if let Some(to) = self.follow(
            ui,
            follow_id,
            self.lane.offset,
            width - left,
            w - left,
            Some(self.cursor_beat() * ppb),
        ) {
            self.lane.offset = to;
        }
        let mut area = ScrollArea::both()
            .scroll_source(scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .scroll_bar_rect(rail)
            .id_salt("lanes")
            .horizontal_scroll_offset(self.lane.offset);
        if let Some(delta) = pan {
            let offset = vec2(self.lane.offset, state.scroll_y) - delta;
            area = area.scroll_offset(
                offset.clamp(Vec2::ZERO, vec2((w - width).max(0.), (h - height).max(0.))),
            );
        }
        let head = 31. + cue_h;
        let below = self.glide_rows(ui.ctx(), state.scroll_y, height - head, h - head, |i| {
            let top = rows.positions.get(i).copied().flatten()?;
            Some((top, top + row))
        });
        if let Some(y) = self.lane.reveal.take().or(below) {
            area = area.vertical_scroll_offset(y);
        }
        self.guide.timeline(self.lane.offset, width - left, ppb);
        let scroll = area
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let dot = 1. / ui.ctx().pixels_per_point();
                let snap = |v: f32| (v / dot).round() * dot;
                let x0 = r.left() + left;
                let y0 = r.top() + 31. + cue_h;
                let pinned = pos2(
                    snap(r.min.x + viewport.min.x),
                    snap(r.min.y + viewport.min.y),
                );
                let lane_top = pinned.y + 31. + cue_h;
                let header = ui.painter().clone();
                let view = Rect::from_min_max(pos2(pinned.x + left, r.top()), r.max);
                let p = header.with_clip_rect(header.clip_rect().intersect(view));
                self.guide.ruler(x0, ppb, p.clip_rect());
                let ruler =
                    Rect::from_min_max(pos2(x0, pinned.y + cue_h), pos2(r.right(), lane_top));
                // Keep the label gutter continuous with the toolbar, even when
                // the tracks have scrolled behind the pinned cue and ruler rows.
                header.rect_filled(r.with_min_y(lane_top), 0., PANEL);
                p.rect_filled(view.with_min_y(pinned.y).with_max_y(lane_top), 0., PANEL);
                p.rect_filled(Rect::from_min_max(pos2(x0, lane_top), r.max), 0., BASE);
                if !self.panes.tracks_hidden {
                    text(
                        &header,
                        pinned + vec2(14., 16. + cue_h),
                        Align2::LEFT_CENTER,
                        format!(
                            "{}  {}",
                            self.project.tracks.len(),
                            if self.project.tracks.len() == 1 {
                                "TRACK"
                            } else {
                                "TRACKS"
                            }
                        ),
                        11.,
                        DIM,
                    );
                }
                if cue_h > 0. {
                    if !self.panes.tracks_hidden {
                        let mid = pinned + vec2(25., cue_h * 0.5);
                        icon(&header, mid, Icon::Pen, DIM);
                        anchored_text(
                            &header,
                            mid + vec2(17., 0.),
                            Align::Min,
                            "Markers",
                            FontId::proportional(12.),
                            DIM,
                        );
                    }
                    let strip = Rect::from_min_max(pos2(x0, pinned.y), ruler.right_top());
                    let lane = ui.interact(
                        strip.intersect(view),
                        ui.id().with("cue lane"),
                        Sense::click(),
                    );
                    menu.ruler(&lane, self, x0, ppb, None);
                    let mut cues: Vec<_> = self.project.cues.iter().enumerate().collect();
                    cues.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
                    for (k, &(index, c)) in cues.iter().enumerate() {
                        let x = x0 + c.start * ppb;
                        let end = cues.get(k + 1).map_or(r.right(), |v| x0 + v.1.start * ppb);
                        let cue = Rect::from_min_size(
                            pos2(x + 1., pinned.y + 2.),
                            vec2((end - x - 3.).max(5.), cue_h - 3.),
                        );
                        if !p.clip_rect().intersects(cue) {
                            continue;
                        }
                        let col = if c.lyric {
                            VIOLET.lerp_to_gamma(FG, 0.28)
                        } else {
                            AMBER
                        };
                        p.rect_filled(
                            cue,
                            3.,
                            PANEL.lerp_to_gamma(
                                col,
                                if self.dock == Dock::Cues
                                    && (index == self.selected_cue
                                        || self.cues_selected.contains(&index))
                                {
                                    0.20
                                } else {
                                    0.07
                                },
                            ),
                        );
                        p.rect_filled(
                            Rect::from_min_size(cue.min, vec2(3., cue.height())),
                            2.,
                            col,
                        );
                        if c.lyric {
                            for w in c.words.iter() {
                                let xx = x + w.start * ppb;
                                if xx < cue.right() {
                                    p.line_segment(
                                        [pos2(xx, cue.bottom() - 3.), pos2(xx, cue.bottom())],
                                        Stroke::new(1.0_f32, col),
                                    );
                                }
                            }
                        }
                        if cue.width() > 20. {
                            let preview = c
                                .text
                                .lines()
                                .map(str::trim)
                                .find(|line| !line.is_empty())
                                .unwrap_or(if c.lyric { "Lyric" } else { "Note" });
                            let mut job = eframe::egui::text::LayoutJob::simple_singleline(
                                preview.into(),
                                bold(12.),
                                FG,
                            );
                            job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(
                                cue.width() - 14.,
                            );
                            let g = p.layout_job(job);
                            let pos = ink_origin(&g, cue.left_center() + vec2(9., 0.), Align::Min);
                            p.with_clip_rect(p.clip_rect().intersect(cue))
                                .galley(pos, g, FG);
                        }
                        light(&p, cue, 3., self.glow.level(Mark::Cue(c.start.to_bits())));
                        let cue_hit = ui.interact(
                            cue.intersect(view),
                            ui.id().with(("cue", k)),
                            Sense::click_and_drag(),
                        );
                        menu.ruler(&cue_hit, self, x0, ppb, Some(index));
                        if cue_hit.dragged_by(PointerButton::Primary)
                            && let Some(pos) = cue_hit.interact_pointer_pos()
                        {
                            let at = grid
                                .unless_shift(ui.ctx())
                                .snap(&meter, 0., (pos.x - x0) / ppb)
                                .max(0.);
                            p.vline(
                                x0 + at * ppb,
                                strip.top()..=r.bottom(),
                                Stroke::new(2_f32, ACCENT),
                            );
                        }
                        if cue_hit.drag_stopped_by(PointerButton::Primary)
                            && let Some(pos) = cue_hit.interact_pointer_pos()
                        {
                            let mut value = (*c).clone();
                            value.start = grid
                                .unless_shift(ui.ctx())
                                .snap(&meter, 0., (pos.x - x0) / ppb)
                                .max(0.);
                            move_cue = Some((index, value));
                        }
                        if cue_hit.double_clicked() {
                            move_cue = Some((index, (*c).clone()));
                        }
                        let cue_hit = cue_hit.on_hover_text(&c.text);
                        if cue_hit.clicked() {
                            picked = Some((index, cue_hit));
                        }
                    }
                }
                timeline_grid(
                    &p,
                    self.transport_meter(),
                    Rect::from_min_max(pos2(x0, lane_top), r.max),
                    ppb,
                    pinned.y + 14. + cue_h,
                );
                let rail = ruler.with_min_y(lane_top - 7.);
                p.rect_filled(rail, 0., RAISED);
                if self.project.repeat {
                    lanes::wash(
                        &p,
                        Rect::from_x_y_ranges(
                            x0 + self.project.loop_start * ppb..=x0 + self.project.loop_end * ppb,
                            rail.y_range(),
                        ),
                        0.88,
                    );
                }
                let hit = ui
                    .interact(
                        ruler.intersect(view),
                        ui.id().with("ruler"),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                menu.ruler(&hit, self, x0, ppb, None);
                if hit.hover_pos().is_some_and(|p| p.y >= lane_top - 9.) {
                    hit.clone()
                        .on_hover_cursor(CursorIcon::Crosshair)
                        .on_hover_text("Drag to loop bars");
                } else {
                    hit.clone().on_hover_text(
                        "Drag to scrub · Shift-drag to select bars · Drag the bottom strip to loop",
                    );
                }
                let selecting = state.gesture(&hit, self, x0, ppb);
                if !selecting && pan.is_none() && !hit.drag_stopped_by(PointerButton::Secondary) {
                    self.ruler_input(&hit, x0, ppb, 0., grid);
                }
                if let Some((a, b)) = self.selected_range {
                    lanes::wash(
                        &p,
                        Rect::from_min_max(
                            pos2(x0 + a * ppb, ruler.top()),
                            pos2(x0 + b * ppb, r.bottom()),
                        ),
                        0.18,
                    );
                }
                self.ghost
                    .label(&self.project, &p, pos2(x0, pinned.y), ppb, cue_h);
                let cursor = x0 + self.cursor_beat() * ppb;
                let timeline = if cursor >= view.left() {
                    header.with_clip_rect(header.clip_rect().intersect(view.expand2(vec2(6., 0.))))
                } else {
                    p.clone()
                };
                let prev_clip = ui.clip_rect();
                let body = Rect::from_min_max(pos2(pinned.x, lane_top), r.max);
                ui.set_clip_rect(prev_clip.intersect(body));
                let header = ui.painter().clone();
                let view = view.intersect(body);
                let mut band = None;
                let mut landing = None;
                let p = header.with_clip_rect(header.clip_rect().intersect(view));
                rows.paint(ui, self, pinned.x, y0, prev_clip.width());
                for i in 0..self.project.tracks.len() {
                    let Some(top) = rows.positions.get(i).copied().flatten() else {
                        continue;
                    };
                    let y = y0 + top;
                    let head = Rect::from_min_size(pos2(pinned.x, y), vec2(left, row));
                    let id = ui.id().with(("track", i));
                    // What is being dragged stays, or the drag would end.
                    let dragged = ui.ctx().dragged_id().is_some_and(|d| {
                        d == id || d == id.with("lane") || (self.drag.is_some() && i == self.track)
                    });
                    if !dragged && !ui.is_rect_visible(Rect::from_min_size(head.min, vec2(w, row)))
                    {
                        continue;
                    }
                    let col = tint(self.project.tracks[i].tint, color(i));
                    let hp = &header;
                    let selected = i == self.track;
                    let lit = self.track_lit(i);
                    if !self.panes.tracks_hidden {
                        hp.rect_filled(head, 0., if lit { shade(col, 0.21) } else { PANEL });
                        hp.rect_filled(
                            Rect::from_min_size(head.min + vec2(1., 4.), vec2(3., row - 8.)),
                            2.,
                            col,
                        );
                        line(hp, head.min, pos2(r.right(), y), SEAM);
                        let name_rect = Rect::from_min_max(
                            head.min + vec2(if left > 180. { 42. } else { 11. }, 0.),
                            head.max - vec2(59., 0.),
                        );
                        let names = hp.with_clip_rect(hp.clip_rect().intersect(name_rect));
                        let t = &self.project.tracks[i];
                        if left > 180. {
                            let pos = head.left_center() + vec2(22., 0.);
                            let draw = if row < 32. { icon } else { heading_icon };
                            draw(hp, pos, Icon::Instrument(t.sound), FG);
                        }
                        // A low row has room for the name only.
                        let low = row < 42.;
                        for (label, dy, font, ink) in [
                            (t.name.as_str(), if low { 0. } else { -9. }, bold(13.5), FG),
                            (t.sound.name(), 10., FontId::proportional(11.6), DIM),
                        ] {
                            if low && dy > 0. {
                                continue;
                            }
                            let mut job = eframe::egui::text::LayoutJob::simple_singleline(
                                label.into(),
                                font,
                                ink,
                            );
                            job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(
                                name_rect.width() - 4.,
                            );
                            let g = names.layout_job(job);
                            names.galley(
                                ink_origin(&g, name_rect.left_center() + vec2(0., dy), Align::Min),
                                g,
                                ink,
                            );
                        }
                        if row > 58. {
                            level(
                                hp,
                                Rect::from_min_size(
                                    head.right_center() + vec2(-54., 17.),
                                    vec2(47., 3.),
                                ),
                                self.meters.track(self.project.tracks[i].id.0).level(),
                                false,
                            );
                        }
                        let name_hit = ui.interact(name_rect, id, Sense::click_and_drag());
                        if name_hit.dragged_by(PointerButton::Primary)
                            && let Some(pos) = name_hit.interact_pointer_pos()
                        {
                            held = Some(pos);
                            if let Some(to) = rows.target(pos.y - y0, row) {
                                landing = Some((i, to));
                            }
                        }
                        if name_hit.drag_stopped_by(PointerButton::Primary)
                            && let Some(pos) = name_hit.interact_pointer_pos()
                            && let Some(to) = rows.target(pos.y - y0, row)
                        {
                            drop_track = Some((i, to));
                        }
                        let _owner = owner(&self.project.tracks[i].name);
                        let name_hit = name_hit.named("Track");
                        menu.track(&name_hit, self, i);
                        let name_hit = name_hit.on_hover_cursor(CursorIcon::PointingHand);
                        if name_hit.clicked() {
                            self.pick_track(i, &name_hit)
                        }
                        let old = selection::Mix::of(&self.project.tracks[i]);
                        let t = &mut self.project.tracks[i];
                        for (dx, key, on, accent) in [
                            (43., "M", &mut t.mute, AMBER),
                            (17., "S", &mut t.solo, MINT),
                        ] {
                            let rect = Rect::from_center_size(
                                head.right_center() - vec2(dx, 0.),
                                vec2(24., 25.),
                            );
                            if latch(ui, id.with(key), rect, key, *on, accent).clicked() {
                                *on = !*on
                            }
                        }
                        if row >= 70. {
                            let slot = Rect::from_min_max(
                                pos2(name_rect.left() + 5., head.bottom() - 17.),
                                pos2(head.right() - 66., head.bottom() - 5.),
                            );
                            volume(ui, id.with("volume"), slot, &mut t.volume_db, col);
                        }
                        self.share_mix(i, old);
                        let edge = ui
                            .interact(
                                Rect::from_x_y_ranges(
                                    head.left()..=head.right() - 8.,
                                    head.bottom() - 4. ..=head.bottom() + 1.,
                                ),
                                id.with("height"),
                                Sense::click_and_drag(),
                            )
                            .on_hover_cursor(CursorIcon::ResizeVertical)
                            .on_hover_text(if cfg!(target_os = "macos") {
                                "Drag to resize the tracks · Option+wheel · Double-click to reset"
                            } else {
                                "Drag to resize the tracks · Alt+wheel · Double-click to reset"
                            });
                        if edge.double_clicked() {
                            tall = Some(None);
                        } else if edge.dragged_by(PointerButton::Primary) {
                            // Every row above grows too, so share the way.
                            let above = rows.positions[..=i].iter().flatten().count() as f32;
                            let next = row + edge.drag_delta().y / above;
                            tall = Some(Some(next.clamp(28., 220.)));
                        }
                    } else {
                        line(hp, head.min, pos2(r.right(), y), SEAM);
                        hp.rect_filled(
                            Rect::from_min_size(head.min + vec2(1., 4.), vec2(3., row - 8.)),
                            1.,
                            col,
                        );
                    }
                    let id_now = self.project.tracks[i].id.0;
                    let lit = [Mark::Track(id_now), Mark::Mix(id_now)]
                        .map(|m| self.glow.level(m))
                        .into_iter()
                        .fold(0., f32::max);
                    light(hp, head.shrink(2.), 4., lit);
                    let whole = Rect::from_min_max(head.min, pos2(r.right(), head.bottom()));
                    self.guide
                        .spot(guide::Spot::Track(id_now), whole, hp.clip_rect());
                    let lane = Rect::from_min_max(pos2(x0, y), pos2(r.right(), y + row));
                    let empty = ui.interact(
                        lane.intersect(view),
                        id.with("lane"),
                        Sense::click_and_drag(),
                    );
                    if let Some(rect) = selection::marquee_in(&empty, &p, pos2(x0, y0)) {
                        let mut picked = self.clips_selected.clone();
                        if self.picked == Picked::Clip {
                            picked.extend(self.clip.map(|j| (self.track, j)));
                        }
                        band = Some((rect, selection::band_base(&empty, &picked)));
                        held = empty.interact_pointer_pos();
                    }
                    menu.grid(&empty, &self.project, i, x0, ppb, grid);
                    if self.project.tracks[i].sound == Sound::Audio {
                        menu.audio_lane(&empty, &self.project, i, x0, ppb, grid);
                    }
                    let t = &mut self.project.tracks[i];
                    if empty.double_clicked()
                        && t.sound != Sound::Audio
                        && let Some(pos) = empty.interact_pointer_pos()
                    {
                        let clip = pattern(&meter, (pos.x - x0) / ppb);
                        if t.fits(clip.start, clip.length, None) {
                            t.clips.push(clip);
                            let n = t.clips.len() - 1;
                            let drums = t.sound == Sound::Drums;
                            self.select(i, Some(n));
                            self.dock = Dock::Editor;
                            self.ghost.roll(0., None, drums);
                        } else {
                            self.status = "Choose an empty bar for a new clip".into();
                        }
                    }
                    for j in 0..self.project.tracks[i].clips.len() {
                        let t = &self.project.tracks[i];
                        let c = &t.clips[j];
                        let rect = Rect::from_min_size(
                            pos2(x0 + c.start * ppb + 1., y + 3.),
                            vec2((c.length * ppb - 2.).max(4.), row - 6.),
                        );
                        if !p.clip_rect().intersects(rect)
                            && !(selected && self.clip == Some(j) && self.drag.is_some())
                        {
                            continue;
                        }
                        let mut response = ui
                            .interact(rect.intersect(view), id.with(j), Sense::click_and_drag())
                            .on_hover_cursor(CursorIcon::Grab);
                        response.widget_info(|| {
                            let c = &t.clips[j];
                            let bar = meter.bar_at(c.start);
                            let name = format!("Clip · {} · {} · bar {bar}", c.name, t.name);
                            WidgetInfo::labeled(WidgetType::Button, true, name)
                        });
                        menu.clip(&response, self, (i, j), x0, ppb);
                        // Alt shows where a click cuts, and still copies when dragged.
                        if ui.input(|i| i.modifiers.alt)
                            && self.drag.is_none()
                            && let Some(pos) = response.hover_pos()
                        {
                            let at = grid.snap(&meter, 0., (pos.x - x0) / ppb);
                            let c = &self.project.tracks[i].clips[j];
                            if at > c.start && at < c.end() {
                                let x = x0 + at * ppb;
                                p.vline(x, rect.y_range(), Stroke::new(1.5_f32, FG));
                                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                                if response.clicked() {
                                    cut = Some(((i, j), at));
                                }
                            }
                        }
                        let t = &self.project.tracks[i];
                        let c = &t.clips[j];
                        let resize = ui.input(|i| {
                            i.pointer
                                .press_origin()
                                .is_some_and(|pos| on_edge(rect, pos, RESIZE_WIDTH))
                        });
                        if !lifted.contains(&(i, j)) {
                            let named = draw_clip(
                                &p,
                                rect,
                                c,
                                &self.project,
                                tint(c.tint, col),
                                if (selected && self.clip == Some(j) && self.picked == Picked::Clip)
                                    || self.clips_selected.contains(&(i, j))
                                {
                                    ClipState::Selected
                                } else {
                                    ClipState::Normal
                                },
                                t.disabled || t.mute || c.muted,
                            );
                            if !named && !c.name.is_empty() {
                                response = response.on_hover_text(&c.name);
                            }
                            light(&p, rect, 4., self.glow.level(Mark::Clip(c.id.0)));
                            self.guide
                                .spot(guide::Spot::Clip(c.id.0), rect, p.clip_rect());
                        }
                        let left_edge =
                            |pos: Pos2| pos.x < rect.left() + RESIZE_WIDTH.min(rect.width() / 3.);
                        let edge = if resize {
                            1
                        } else if ui.input(|i| i.pointer.press_origin().is_some_and(left_edge)) {
                            2
                        } else {
                            0
                        };
                        let original = (c.start, c.length, edge);
                        if response
                            .hover_pos()
                            .is_some_and(|pos| left_edge(pos) || on_edge(rect, pos, RESIZE_WIDTH))
                            || response.dragged_by(PointerButton::Primary) && edge != 0
                        {
                            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                        }
                        if cut.is_none() && selection::starts_selection(&response) {
                            self.pick_clip(i, j, &response);
                            self.dock = Dock::Editor;
                            // Ctrl only picks, even when the hand slips.
                            let picks = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                            if response.drag_started_by(PointerButton::Primary) && !picks {
                                self.drag = Some(original)
                            }
                        }
                        if (response.dragged_by(PointerButton::Primary)
                            || response.drag_stopped_by(PointerButton::Primary))
                            && let Some((start, len, edge)) = self.drag
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                            // Ask before data_mut: it holds the lock this question needs.
                            let started = response.drag_started_by(PointerButton::Primary);
                            let origin = ui.ctx().data_mut(|d| {
                                let v = d.get_temp_mut_or_default::<f32>(response.id.with("press"));
                                // From the start of the song, so scrolling keeps the grip.
                                if started {
                                    *v = press.x - x0;
                                }
                                *v
                            });
                            held = Some(pos);
                            let base = if edge == 1 { start + len } else { start };
                            let at = grid
                                .unless_shift(ui.ctx())
                                .snap(&meter, 0., base + (pos.x - x0 - origin) / ppb)
                                .max(0.);
                            let to = rows.target(pos.y - y0, row).unwrap_or(i);
                            let drag = commands::ClipDrag {
                                anchor: (i, j),
                                to,
                                at,
                                edge,
                                delta: at - base,
                                copy: ui.input(|i| i.modifiers.alt),
                            };
                            moving = Some(drag);
                            if response.drag_stopped_by(PointerButton::Primary) {
                                drop_clip = Some(drag);
                            }
                        }
                    }
                    let top = y + if row > 58. { 21. } else { 6. };
                    let over = Rect::from_min_max(pos2(x0, top), pos2(x0 + w, y + row - 7.));
                    self.lane_over_clips(&p, i, over, ppb);
                }
                if let Some((b, mut ids)) = band {
                    for (i, t) in self.project.tracks.iter().enumerate() {
                        let Some(top) = rows.positions.get(i).copied().flatten() else {
                            continue;
                        };
                        for (j, c) in t.clips.iter().enumerate() {
                            if b.intersects(Rect::from_min_size(
                                pos2(x0 + c.start * ppb + 1., y0 + top + 3.),
                                vec2((c.length * ppb - 2.).max(4.), row - 6.),
                            )) {
                                ids.insert((i, j));
                            }
                        }
                    }
                    self.set_clips(ids, None);
                }
                if let Some((i, to)) = landing {
                    // Exactly where a release puts the tracks.
                    let (order, pos) = commands::landing(self, i, to);
                    let place = |k: usize| rows.positions.get(k).copied().flatten();
                    let lifted = context::track_ids(self, i);
                    let after = order.get(pos + lifted.len()).and_then(|&k| place(k));
                    let last = order[..pos].last().and_then(|&k| place(k));
                    let y = after.or(last.map(|top| top + row)).unwrap_or(rows.height);
                    for top in lifted.iter().filter_map(|&k| place(k)) {
                        let r = Rect::from_min_size(pos2(pinned.x, y0 + top), vec2(left, row));
                        header.rect_filled(r, 0., PANEL.gamma_multiply(0.6));
                    }
                    header.hline(prev_clip.x_range(), y0 + y, Stroke::new(2_f32, ACCENT));
                }
                if let Some(drag) = moving {
                    self.draw_dragged(&p, drag, &rows, pos2(x0, y0), ppb, row);
                }
                self.ghost
                    .clips(&self.project, &p, pos2(x0, y0), ppb, row, |i| {
                        rows.positions.get(i).copied().flatten()
                    });
                self.compare_clips(ui, &p, pos2(x0, y0), ppb, row);
                for (g, level) in self.glow.gone().filter(|(g, _)| g.clip.is_none()) {
                    let i = self.project.tracks.iter().position(|t| t.id.0 == g.track);
                    if let Some(top) = i.and_then(|i| rows.positions.get(i).copied().flatten()) {
                        let rect = Rect::from_min_size(
                            pos2(x0 + g.start * ppb + 1., y0 + top + 3.),
                            vec2((g.length * ppb - 2.).max(4.), row - 6.),
                        );
                        ghost(&p, rect, 4., level);
                    }
                }
                if self.project.tracks.is_empty() {
                    text(
                        &p,
                        r.center() - vec2(0., 14.),
                        Align2::CENTER_CENTER,
                        "Start with a sound",
                        19.,
                        FG,
                    );
                    text(
                        &p,
                        r.center() + vec2(0., 14.),
                        Align2::CENTER_CENTER,
                        "Add a track, drop audio or MIDI, or ask the Producer.",
                        14.,
                        DIM,
                    )
                }
                ui.set_clip_rect(prev_clip);
                playhead(&timeline, cursor, pinned.y, r.bottom())
            });
        ui.spacing_mut().scroll = previous;
        self.lane.offset = scroll.state.offset.x;
        if pan.is_none() {
            self.follow_settled(ui, follow_id, self.lane.offset);
        }
        state.scroll_y = scroll.state.offset.y;
        let lanes = Rect::from_min_max(
            scroll.inner_rect.min + vec2(left, 31. + cue_h),
            scroll.inner_rect.max,
        );
        self.receive(ui, lanes, &rows, row, ppb, state.scroll_y);
        self.receive_files(ui, lanes, &rows, row, ppb, state.scroll_y);
        let carried = DragAndDrop::has_any_payload(ui.ctx())
            || self.drop_place.is_some() && ui.input(|i| !i.raw.hovered_files.is_empty());
        let carried = carried.then(|| ui.ctx().pointer_latest_pos()).flatten();
        if let Some(at) = held.or(carried.filter(|p| lanes.contains(*p))) {
            let pull = selection::edge_pull(at, lanes);
            let offset = vec2(self.lane.offset, state.scroll_y);
            let next = offset + pull;
            let end = (MAX_BEATS * ppb - lanes.width()).max(0.);
            let far = if self.drag.is_some() {
                end
            } else {
                (w - width).max(0.)
            };
            let next = next.clamp(Vec2::ZERO, vec2(far, (h - height).max(0.)));
            // Never pull back a view that is already past these limits.
            if pull.x != 0. && (next.x - offset.x) * pull.x > 0. {
                self.lane.offset = next.x;
                ui.ctx().request_repaint();
            }
            if pull.y != 0. && next.y != offset.y {
                self.lane.reveal = Some(next.y);
                ui.ctx().request_repaint();
            }
        }
        self.point_to_edit(ui, lanes, &rows.positions, row, ppb, &mut state.scroll_y);
        if !self.panes.tracks_hidden {
            let area = scroll.inner_rect;
            let x = area.left() + left;
            let handle = Rect::from_x_y_ranges(x - 6. ..=x + 1., area.y_range());
            let hit = ui
                .interact(
                    handle,
                    ui.id().with("track divider"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text("Drag to resize track headers · Double-click to reset");
            let active = hit.dragged_by(PointerButton::Primary) || hit.hovered();
            let ink = if active { ACCENT } else { BORDER };
            ui.painter().vline(
                x - 0.5,
                area.top() + 7.0..=area.bottom(),
                Stroke::new(1.0_f32, ink),
            );
            let grip =
                Rect::from_center_size(pos2(x - 1.5, area.top() + cue_h + 15.), vec2(3., 17.));
            ui.painter().rect_filled(
                grip,
                1.5,
                if active {
                    ACCENT
                } else {
                    DIM.gamma_multiply(0.55)
                },
            );
            if hit.double_clicked() {
                self.panes.track_width = None;
                ui.ctx().request_repaint();
            } else if hit.dragged_by(PointerButton::Primary)
                && let Some(pos) = hit.interact_pointer_pos()
            {
                self.panes.track_width = Some(
                    (pos.x - area.left() - gutter)
                        .clamp(152., (width - gutter - 400.).clamp(152., 420.)),
                );
                ui.ctx().request_repaint();
            }
        }
        if pan.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if let Some(height) = tall {
            self.panes.track_height = height;
            ui.ctx().request_repaint();
        }
        menu.apply(self);
        if let Some((id, at)) = cut {
            self.arrange_edit(|p| crate::edit::split_clips(p, &[id], true, &[at]));
        }
        if let Some((i, to)) = drop_track {
            commands::reorder(self, i, to)
        }
        if let Some(drag) = drop_clip.filter(commands::ClipDrag::changes) {
            commands::drop_clips(self, drag);
            if drag.edge == 0 {
                self.suggest_after_clips();
            }
        }
        if let Some((i, hit)) = picked {
            let mut ids = self.cues_selected.clone();
            ids.insert(self.selected_cue);
            let cues = &self.project.cues;
            let first = selection::pick(&mut ids, i, Some(self.selected_cue), &hit, |ids, from| {
                let (a, b) = (cues[from].start, cues[i].start);
                let between = a.min(b)..=a.max(b);
                ids.extend((0..cues.len()).filter(|&k| between.contains(&cues[k].start)));
            });
            if ids.is_empty() {
                ids.insert(i);
            }
            self.selected_cue = first.unwrap_or(i);
            self.cues_selected = ids;
            self.panes.collapsed = false;
            self.dock = Dock::Cues;
        }
        if let Some((i, c)) = move_cue {
            let at = c.start;
            if at == self.project.cues[i].start {
                self.seek(at)
            } else {
                let by = at - self.project.cues[i].start;
                let ids = self.cues_with(i);
                self.arrange_edit(|p| {
                    for &k in ids.iter().filter(|&&k| k != i) {
                        let mut c = p.cues[k].clone();
                        c.start = (c.start + by).clamp(0., MAX_BEATS);
                        crate::edit::edit_cue(p, Some(k), Some(c))?;
                    }
                    crate::edit::edit_cue(p, Some(i), Some(c))
                });
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
    }
    /// Takes a sound dragged out of the browser.
    fn receive(
        &mut self,
        ui: &Ui,
        lanes: Rect,
        rows: &folders::Rows,
        row: f32,
        ppb: f32,
        scroll_y: f32,
    ) {
        use crate::studio::library::{Item, Place};
        let Some(item) = DragAndDrop::payload::<Item>(ui.ctx()) else {
            return;
        };
        let Some(pos) = ui
            .ctx()
            .pointer_interact_pos()
            .filter(|p| lanes.contains(*p))
        else {
            return;
        };
        let (beat, row_at) = self.drop_spot(ui, pos, lanes, rows, row, ppb, scroll_y);
        let track = row_at.filter(|&i| item.suits(&self.project.tracks[i]));
        let x = lanes.left() + beat * ppb - self.lane.offset;
        let y = match track {
            Some(i) => {
                let top = lanes.top() + rows.positions[i].unwrap_or(0.) - scroll_y;
                top..=top + row
            }
            None => lanes.y_range().into(),
        };
        let p = ui.painter_at(lanes);
        p.vline(x, y, Stroke::new(2_f32, ACCENT));
        if ui.input(|i| i.pointer.any_released()) {
            DragAndDrop::clear_payload(ui.ctx());
            self.library.drop_on((*item).clone(), Place { beat, track });
        }
    }
    /// The snapped beat and the track under the pointer.
    #[allow(clippy::too_many_arguments)]
    fn drop_spot(
        &self,
        ui: &Ui,
        pos: Pos2,
        lanes: Rect,
        rows: &folders::Rows,
        row: f32,
        ppb: f32,
        scroll_y: f32,
    ) -> (f32, Option<usize>) {
        let at = (pos.x - lanes.left() + self.lane.offset) / ppb;
        let grid = self.arrange_grid().unless_shift(ui.ctx());
        let beat = grid.snap(&self.project.meter, 0., at).clamp(0., MAX_BEATS);
        (beat, rows.target(pos.y - lanes.top() + scroll_y, row))
    }
    /// Shows where files from another program would land.
    fn receive_files(
        &mut self,
        ui: &Ui,
        lanes: Rect,
        rows: &folders::Rows,
        row: f32,
        ppb: f32,
        scroll_y: f32,
    ) {
        self.drop_place = None;
        let (names, dropped) = ui.input(|i| {
            let names: Vec<_> = (i.raw.hovered_files.iter())
                .map(|f| f.path.clone().unwrap_or_default())
                .collect();
            (names, !i.raw.dropped_files.is_empty())
        });
        if names.is_empty() && !dropped && self.drops.is_empty() {
            return;
        }
        let pos = ui.ctx().pointer_latest_pos();
        let Some(pos) = pos.filter(|p| lanes.contains(*p) && ui.rect_contains_pointer(lanes))
        else {
            return;
        };
        let (beat, track) = self.drop_spot(ui, pos, lanes, rows, row, ppb, scroll_y);
        let track = track.filter(|&i| self.project.tracks[i].sound == Sound::Audio);
        self.drop_place = Some(crate::studio::library::Place { beat, track });
        let Some(name) = names.first().filter(|_| cfg!(windows)) else {
            return;
        };
        // How long a file is only shows once it is read, so mark one bar.
        let top = track.and_then(|i| rows.positions[i]).unwrap_or(rows.height);
        let length = self.project.meter.signature_at(beat).length();
        let r = Rect::from_min_size(
            lanes.min + vec2(beat * ppb - self.lane.offset, top - scroll_y + 3.),
            vec2(length * ppb, row - 6.),
        );
        let p = ui.painter_at(lanes);
        p.rect_filled(r, 4., ACCENT.gamma_multiply(0.25));
        p.vline(r.left(), r.y_range(), Stroke::new(2_f32, ACCENT));
        let name = name.file_name().unwrap_or_default().to_string_lossy();
        let more = match names.len() {
            0 | 1 => String::new(),
            n => format!("  +{}", n - 1),
        };
        text(
            &p,
            r.left_center() + vec2(8., 0.),
            Align2::LEFT_CENTER,
            format!("{name}{more}"),
            12.,
            FG,
        );
    }
    /// Offers the way to edits that landed out of view. The view never moves by itself.
    fn point_to_edit(
        &mut self,
        ui: &mut Ui,
        lanes: Rect,
        tops: &[Option<f32>],
        row: f32,
        ppb: f32,
        scroll_y: &mut f32,
    ) {
        let (places, label) = self.glow.places();
        let at = |track: u64| {
            let i = self.project.tracks.iter().position(|t| t.id.0 == track)?;
            tops.get(i).copied().flatten()
        };
        let seen = |place: &Edited| match *place {
            Edited::Clip { track, start, end } => {
                let x = |beat: f32| beat * ppb - self.lane.offset;
                x(end) > 0.
                    && x(start) < lanes.width()
                    && at(track)
                        .is_none_or(|y| y + row > *scroll_y && y < *scroll_y + lanes.height())
            }
            Edited::Mixer(_) => self.dock == Dock::Mixer && !self.panes.collapsed,
        };
        let Some(place) = places.first().cloned() else {
            return;
        };
        if places.iter().any(seen) {
            return;
        }
        let text = title(format!("Go to edit · {label}"), 12.);
        let hit = ui.place(
            Rect::from_center_size(
                lanes.center_bottom() - vec2(0., 24.),
                vec2((lanes.width() - 20.).clamp(1., 250.), 28.),
            ),
            InkButton::new(text).fill(RAISED).truncate(),
        );
        if !hit.clicked() {
            return;
        }
        match place {
            Edited::Clip { track, start, .. } => {
                self.lane.offset = (start * ppb - lanes.width() * 0.25).max(0.);
                if let Some(y) = at(track) {
                    *scroll_y = (y - (lanes.height() - row) * 0.5).max(0.);
                    self.lane.reveal = Some(*scroll_y);
                }
            }
            Edited::Mixer(track) => {
                let i = track.and_then(|id| {
                    let mut all = self.project.tracks.iter();
                    all.position(|t| t.id.0 == id)
                });
                if let Some(i) = i {
                    self.select(i, None);
                }
                self.dock = Dock::Mixer;
                self.panes.collapsed = false;
            }
        }
        self.glow.arrive();
        ui.ctx().request_repaint();
    }
}

/// A thin fader for the track headers.
fn volume(ui: &Ui, id: Id, r: Rect, db: &mut f32, col: Color32) {
    const VOLUME: AutomationTarget = AutomationTarget::Volume;
    let hit = ui
        .interact(r, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal)
        .named("Volume");
    let at = VOLUME.normalize(*db).clamp(0., 1.);
    let zero = VOLUME.normalize(0.);
    let next = travel(&hit, at, r.left(), r.width(), false, zero);
    if next != at {
        *db = VOLUME.value(next);
    }
    let active = hit.hovered() || hit.dragged();
    slider_thumb(ui.painter(), r, next, col, active, false);
    hit.on_hover_text(format!("Volume {} · Double-click for 0 dB", units::db(*db)));
}
