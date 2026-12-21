//! Track headers, timeline layout and clip interactions.

use super::clip::draw_clip;
use super::*;

const RESIZE_WIDTH: f32 = 7.;

impl Studio {
    pub(super) fn add_track(&mut self, sound: Sound) {
        if self.project.tracks.len() >= MAX_TRACKS {
            self.status = format!("This project has reached the {MAX_TRACKS}-track limit.");
            return;
        }
        let mut t = Track::new(sound.name(), sound);
        t.clips.push(pattern(&self.project.meter, self.beat));
        self.project.tracks.push(t);
        self.select(self.project.tracks.len() - 1, Some(0));
        self.ghost.arrange(self.beat, Some(self.track), false);
        self.dock = Dock::Editor;
    }
    // Both editors use the same horizontal clock, so a node stays directly
    // below its clip through zoom, meter changes and scrolling.
    pub(crate) fn arrangement_scale(&self, width: f32) -> (f32, f32, f32) {
        let left = self.panes.headers(width);
        let visible = self.producer.preview().unwrap_or(&self.project);
        let meter = self.transport_meter();
        let end = visible
            .tracks
            .iter()
            .map(|t| t.automation.end())
            .fold(visible.beats().max(self.project.loop_end), f32::max);
        let last = meter
            .bar_before(end)
            .max(meter.changes().last().map_or(1, |m| m.bar))
            .max(8);
        let quarters = meter.bar_end(last);
        let ppb = ((width - left) / quarters).max(12.) * self.zoom;
        (left, ppb, (left + quarters * ppb).max(width))
    }

    fn arrangement_header(&mut self, ui: &mut Ui, meter: &MeterMap) {
        ui.horizontal(|ui| {
            let mut first = meter.bar_at(self.project.loop_start);
            let mut last = meter.bar_before(self.project.loop_end);
            let bars = format!("Bars {first} – {last}");
            let zoom = format!("{:.0}%", self.zoom * 100.);
            let width = ui.available_width();
            if width < 540. {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.spacing_mut().button_padding.x = 7.;
            }
            // Reserve all eight controls before adding labels. The time range
            // can grow by several digits and the Producer can resize independently.
            let text_width = |s: &str, size| {
                ui.painter()
                    .layout_no_wrap(s.into(), bold(size), FG)
                    .size()
                    .x
            };
            let gap = ui.spacing().item_spacing.x;
            let button_width = |s: &str| text_width(s, 13.) + 2. * ui.spacing().button_padding.x;
            let mut spare = width - (6. * 30. + 76. + button_width(&zoom) + 7. * gap + 9.);
            let mut fits = |extra: f32| {
                if spare < extra {
                    return false;
                }
                spare -= extra;
                true
            };
            let show_range = fits(button_width(&bars) - 30.);
            let show_add = fits(button_width("+  Add track") - 30.);
            let show_import = fits(text_width("Import", 13.) + 42. - 30.);
            let show_heading = fits(text_width("Arrangement", 16.) + gap + 7.);
            let hidden = self.panes.tracks_hidden;
            let hint = if hidden {
                "Show track headers"
            } else {
                "Hide track headers"
            };
            if tool(ui, Icon::Tracks, hint).clicked() {
                self.panes.tracks_hidden = !hidden;
                toggle_sound(ui.ctx(), hidden);
                ui.ctx().request_repaint();
            }
            if show_heading {
                ui.label(title("Arrangement", 16.));
                ui.add_space(7.);
            }
            ui.add_enabled_ui(self.project.tracks.len() < MAX_TRACKS, |ui| {
                let add = if show_add {
                    ui.ink_button("+  Add track")
                } else {
                    control(ui, Icon::Plus, "", "Add track", RAISED, FG)
                };
                Popup::menu(&add).show(|ui| {
                    for sound in Sound::SYNTHS {
                        if ui.ink_button(sound.name()).clicked() {
                            self.add_track(sound);
                            ui.close()
                        }
                    }
                    if ui.ink_button("Import recording…").clicked() {
                        self.queue(Action::Import);
                        ui.close()
                    }
                });
            })
            .response
            .on_disabled_hover_text(format!("Maximum {MAX_TRACKS} tracks per project"));
            if control(
                ui,
                Icon::Import,
                if show_import { "Import" } else { "" },
                shortcut!("Import audio or MIDI  ·  ", "I"),
                Color32::TRANSPARENT,
                DIM,
            )
            .clicked()
            {
                self.queue(Action::Import)
            }
            aligned_field(ui, &mut self.project.key, 62., 16, Align::Center)
                .on_hover_text("Song key");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Plus, "Zoom in").clicked() {
                    self.zoom = (self.zoom * 1.4).min(10.)
                }
                if ui
                    .ink_small_button(zoom)
                    .on_hover_text("Reset zoom")
                    .clicked()
                {
                    self.zoom = 1.
                }
                if tool(ui, Icon::Minus, "Zoom out").clicked() {
                    self.zoom = (self.zoom / 1.4).max(0.5)
                }
                let range = if show_range {
                    ui.ink_button(bars)
                } else {
                    tool(ui, Icon::Loop, &format!("{bars} · Loop and swing"))
                };
                Popup::menu(&range).show(|ui| {
                    ui.add(switch(&mut self.project.repeat, "Loop playback", MINT));
                    ui.horizontal(|ui| {
                        label(ui, "Bars");
                        let mut change =
                            ui.add(DragValue::new(&mut first).range(1..=last)).changed();
                        label(ui, "to");
                        change |= ui
                            .add(
                                DragValue::new(&mut last)
                                    .range(first..=meter.bar_before(MAX_BEATS)),
                            )
                            .changed();
                        if change {
                            self.project.loop_start = meter.bar_start(first);
                            self.project.loop_end = meter.bar_end(last);
                        }
                    });
                    if ui.ink_button("Fit whole song").clicked() {
                        self.project.loop_start = 0.;
                        self.project.loop_end =
                            meter.bar_end(meter.bar_before(self.project.beats()));
                        ui.close()
                    }
                    let mut swing = self.project.swing * 100.;
                    inspector(ui, "Swing %", &mut swing, 0.0..=100., 0.3);
                    if (swing / 100. - self.project.swing).abs() > 0.0001 {
                        self.project.swing = swing / 100.
                    }
                });
            });
        });
    }

    pub fn arrangement(&mut self, ui: &mut Ui) {
        let mut menu = context::Menus::default();
        let meter = self.project.meter.clone();
        self.arrangement_header(ui, &meter);
        let width = ui.available_width() - 10.;
        let height = ui.available_height() - 4.;
        let (left, ppb, w) = self.arrangement_scale(width);
        let visible = self.producer.preview().unwrap_or(&self.project);
        let cue_h = if visible.cues.is_empty() { 0. } else { 24. };
        let row = ((height - 32. - cue_h) / visible.tracks.len().max(5) as f32).clamp(42., 88.);
        let h = height.max(32. + cue_h + row * visible.tracks.len() as f32);
        let scroll = ScrollArea::both()
            .id_salt("lanes")
            .horizontal_scroll_offset(self.lane.offset)
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let x0 = r.left() + left;
                let y0 = r.top() + 31. + cue_h;
                let pinned = r.min + viewport.min.to_vec2();
                let lane_top = pinned.y + 31. + cue_h;
                let header = ui.painter().clone();
                let view = Rect::from_min_max(pos2(pinned.x + left, r.top()), r.max);
                let p = header.with_clip_rect(header.clip_rect().intersect(view));
                let ruler =
                    Rect::from_min_max(pos2(x0, pinned.y + cue_h), pos2(r.right(), lane_top));
                header.rect_filled(r, 0., PANEL);
                p.rect_filled(
                    Rect::from_min_max(pos2(x0, lane_top), r.max),
                    0.,
                    Color32::from_rgb(8, 10, 18),
                );
                if !self.panes.tracks_hidden {
                    text(
                        &header,
                        pinned + vec2(13., 16. + cue_h),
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
                        icon(&header, pinned + vec2(21., 13.), Icon::Pen, DIM);
                        text(
                            &header,
                            pinned + vec2(36., 12.),
                            Align2::LEFT_CENTER,
                            "Notes & lyrics",
                            12.,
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
                    let mut cues: Vec<_> = self
                        .producer
                        .preview()
                        .unwrap_or(&self.project)
                        .cues
                        .iter()
                        .enumerate()
                        .collect();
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
                        let proposed = index >= self.project.cues.len();
                        let col = if proposed {
                            ACCENT
                        } else if c.lyric {
                            PINK
                        } else {
                            AMBER
                        };
                        p.rect_filled(
                            cue,
                            3.,
                            PANEL.lerp_to_gamma(
                                col,
                                if self.dock == Dock::Cues && index == self.selected_cue {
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
                        let cue_hit = ui.interact(
                            cue.intersect(view),
                            ui.id().with(("cue", k)),
                            Sense::click(),
                        );
                        if !proposed {
                            menu.ruler(&cue_hit, self, x0, ppb, Some(index));
                        }
                        if cue_hit.on_hover_text(&c.text).clicked() {
                            if proposed {
                                continue;
                            }
                            self.selected_cue = index;
                            self.panes.collapsed = false;
                            self.dock = Dock::Cues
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
                if self.project.repeat {
                    let x = x0 + self.project.loop_start * ppb;
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(x, lane_top - 4.),
                            vec2((self.project.loop_end - self.project.loop_start) * ppb, 3.),
                        ),
                        1.,
                        ACCENT,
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
                self.ruler_input(&hit, x0, ppb, 0.);
                if hit.clicked() || hit.drag_stopped() {
                    let b = self.cursor_beat();
                    self.ghost.arrange(b, None, true);
                }
                self.ghost.label(&p, pos2(x0, pinned.y), ppb);
                let timeline = p.clone();
                let prev_clip = ui.clip_rect();
                let body = Rect::from_min_max(pos2(pinned.x, lane_top), r.max);
                ui.set_clip_rect(prev_clip.intersect(body));
                let header = ui.painter().clone();
                let view = view.intersect(body);
                let mut band = None;
                let p = header.with_clip_rect(header.clip_rect().intersect(view));
                for i in 0..self.project.tracks.len() {
                    let y = y0 + i as f32 * row;
                    let head = Rect::from_min_size(pos2(pinned.x, y), vec2(left, row));
                    if !ui.is_rect_visible(Rect::from_min_size(head.min, vec2(w, row))) {
                        continue;
                    }
                    let col = context::tint(self.project.tracks[i].tint, color(i));
                    let hp = &header;
                    let selected = i == self.track;
                    let id = ui.id().with(("track", i));
                    if !self.panes.tracks_hidden {
                        hp.rect_filled(head, 0., if selected { shade(col, 0.21) } else { PANEL });
                        hp.rect_filled(
                            Rect::from_min_size(head.min + vec2(1., 4.), vec2(3., row - 8.)),
                            2.,
                            col,
                        );
                        line(
                            hp,
                            head.min,
                            pos2(r.right(), y),
                            Color32::from_rgb(39, 44, 63),
                        );
                        let name_rect = Rect::from_min_max(
                            head.min + vec2(if left > 180. { 42. } else { 11. }, 0.),
                            head.max - vec2(59., 0.),
                        );
                        let names = hp.with_clip_rect(hp.clip_rect().intersect(name_rect));
                        let t = &self.project.tracks[i];
                        if left > 180. {
                            let pos = head.left_center() + vec2(22., 0.);
                            icon(hp, pos, Icon::Instrument(t.sound), col);
                        }
                        for (label, dy, font, ink) in [
                            (t.name.as_str(), -9., bold(13.5), FG),
                            (t.sound.name(), 10., FontId::proportional(11.6), DIM),
                        ] {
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
                                self.levels.get(i).copied().unwrap_or_default(),
                                false,
                            );
                        }
                        let name_hit = ui.interact(name_rect, id, Sense::click());
                        menu.track(&name_hit, self, i);
                        if name_hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            self.select(i, (!t.clips.is_empty()).then_some(0))
                        }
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
                    } else {
                        line(
                            hp,
                            head.min,
                            pos2(r.right(), y),
                            Color32::from_rgb(39, 44, 63),
                        );
                        hp.rect_filled(
                            Rect::from_min_size(head.min + vec2(1., 4.), vec2(3., row - 8.)),
                            1.,
                            col,
                        );
                    }
                    let lane = Rect::from_min_max(pos2(x0, y), pos2(r.right(), y + row));
                    let empty = ui.interact(
                        lane.intersect(view),
                        id.with("lane"),
                        Sense::click_and_drag(),
                    );
                    if let Some(rect) = selection::marquee(&empty, &p) {
                        band = Some(rect);
                    }
                    menu.grid(&empty, &self.project, i, x0, ppb, self.snap);
                    let t = &mut self.project.tracks[i];
                    if empty.double_clicked()
                        && t.sound != Sound::Audio
                        && let Some(pos) = empty.interact_pointer_pos()
                    {
                        let clip = pattern(&meter, (pos.x - x0) / ppb);
                        if t.fits(clip.start, clip.length, None) {
                            t.clips.push(clip);
                            let n = t.clips.len() - 1;
                            self.select(i, Some(n));
                            self.dock = Dock::Editor;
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
                        let response = ui
                            .interact(rect.intersect(view), id.with(j), Sense::click_and_drag())
                            .on_hover_cursor(CursorIcon::Grab);
                        menu.clip(&response, self, i, j);
                        let resize = ui.input(|i| {
                            i.pointer
                                .press_origin()
                                .is_some_and(|pos| on_edge(rect, pos, RESIZE_WIDTH))
                        });
                        draw_clip(
                            &p,
                            rect,
                            c,
                            &self.project,
                            context::tint(c.tint, col),
                            (selected && self.clip == Some(j))
                                || self.clips_selected.contains(&(i, j)),
                            t.mute || c.muted,
                        );
                        let original = (c.start, c.length, if resize { 1 } else { 0 });
                        if response
                            .hover_pos()
                            .is_some_and(|pos| on_edge(rect, pos, RESIZE_WIDTH))
                            || response.dragged() && self.drag.is_some_and(|d| d.2 == 1)
                        {
                            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                        }
                        if response.drag_stopped()
                            && let Some((_, old_length, 1)) = self.drag
                            && c.length > old_length
                        {
                            self.ghost.arrange(c.start + old_length, None, false);
                        }
                        if selection::starts_selection(&response) {
                            self.pick_clip(i, j, &response);
                            self.dock = Dock::Editor;
                            if response.drag_started() {
                                self.drag = Some(original)
                            }
                        }
                        if response.dragged()
                            && let Some((start, len, edge)) = self.drag
                        {
                            let dx = ui.input(|i| {
                                i.pointer
                                    .interact_pos()
                                    .zip(i.pointer.press_origin())
                                    .map(|(a, b)| a - b)
                                    .unwrap_or_default()
                                    .x
                            });
                            let t = &mut self.project.tracks[i];
                            let (pos, size) = if edge == 0 {
                                (
                                    snap_at(&meter, 0., start + dx / ppb, self.snap)
                                        .clamp(0., MAX_BEATS - len),
                                    len,
                                )
                            } else {
                                let min = t.clips[j]
                                    .notes
                                    .iter()
                                    .map(|n| n.start + 0.01)
                                    .fold(0.25, f32::max);
                                (
                                    start,
                                    (snap_at(&meter, start, start + len + dx / ppb, self.snap)
                                        - start)
                                        .max(min)
                                        .min(MAX_BEATS - start),
                                )
                            };
                            if edge == 0 && self.clips_selected.len() > 1 {
                                let delta = pos - t.clips[j].start;
                                self.move_clips(delta);
                            } else if t.fits(pos, size, Some(j)) {
                                t.clips[j].start = pos;
                                t.clips[j].length = size;
                            } else {
                                self.status = "Clips on one track need separate time ranges".into()
                            }
                        }
                    }
                }
                if let Some(b) = band {
                    let mut ids = std::collections::BTreeSet::new();
                    for (i, t) in self.project.tracks.iter().enumerate() {
                        for (j, c) in t.clips.iter().enumerate() {
                            if b.intersects(Rect::from_min_size(
                                pos2(x0 + c.start * ppb + 1., y0 + i as f32 * row + 3.),
                                vec2((c.length * ppb - 2.).max(4.), row - 6.),
                            )) {
                                ids.insert((i, j));
                            }
                        }
                    }
                    self.set_clips(ids, None);
                }
                self.ghost.clips(&p, pos2(x0, y0), ppb, row);
                self.compare_clips(ui, &p, pos2(x0, y0), ppb, row);
                if let Some(proposal) = self.producer.preview() {
                    for (i, t) in proposal.tracks.iter().enumerate() {
                        for (j, c) in t.clips.iter().enumerate() {
                            if self.project.tracks.get(i).and_then(|t| t.clips.get(j)) == Some(c) {
                                continue;
                            }
                            let y = y0 + i as f32 * row;
                            if i >= self.project.tracks.len() {
                                text(
                                    &header,
                                    pos2(pinned.x + 14., y + row / 2.),
                                    Align2::LEFT_CENTER,
                                    &t.name,
                                    14.,
                                    PINK,
                                );
                            }
                            let rect = Rect::from_min_size(
                                pos2(x0 + c.start * ppb + 1., y + 3.),
                                vec2((c.length * ppb - 2.).max(4.), row - 6.),
                            );
                            draw_clip(&p, rect, c, proposal, PINK, true, false);
                            gradient(&p, Rect::from_min_size(rect.min, vec2(rect.width(), 3.)));
                            if rect.width() > 50. {
                                icon(&p, rect.right_top() + vec2(-13., 10.), Icon::Stars, BASE)
                            }
                        }
                    }
                }
                if self.project.tracks.is_empty() && self.producer.preview().is_none() {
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
                playhead(
                    &timeline,
                    x0 + self.cursor_beat() * ppb,
                    pinned.y,
                    r.bottom(),
                )
            });
        self.lane.offset = scroll.state.offset.x;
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
            let active = hit.dragged() || hit.hovered();
            let ink = if active { ACCENT } else { BORDER };
            ui.painter()
                .vline(x - 0.5, area.y_range(), Stroke::new(1.0_f32, ink));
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
            } else if hit.dragged()
                && let Some(pos) = hit.interact_pointer_pos()
            {
                self.panes.track_width =
                    Some((pos.x - area.left()).clamp(152., (width - 400.).clamp(152., 420.)));
                ui.ctx().request_repaint();
            }
        }
        menu.apply(self);
    }
}
