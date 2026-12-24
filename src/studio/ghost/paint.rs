//! Draw the pending suggestion over the piano roll, drum grid, arrangement,
//! marker strip and lyric editor. Nothing here takes part in hit testing except
//! the small control that names the suggestion.
use super::*;
use crate::suggest::Suggestion;
use std::sync::Arc;

/// Where the control sits: a point, which corner of it, and its bounds.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    at: Pos2,
    pivot: Align2,
    bounds: Rect,
}

/// How the lyric field shows the end of the suggested line.
#[derive(Clone, Copy)]
pub(super) struct Field {
    body: Rect,
    index: usize,
    /// The control does not fit beside the words.
    cramped: bool,
    /// Some of the ending is outside the field.
    hidden: bool,
}

/// Where the words of a suggested lyric start, after their bar and beat.
const LINE_START: f32 = 52.;

/// Room set aside for the control before its text is laid out.
const CONTROL: Vec2 = vec2(360., 40.);

pub(super) enum Press {
    Accept,
    Listen,
    Prev,
    Next,
    Track(usize),
}

impl Ghost {
    fn show(&self, spot: Spot) {
        if spot.bounds.is_positive() {
            self.visible.set(true);
            self.spot.set(Some(spot));
        }
    }

    /// An outline in the track's color. The bar Ctrl+Right takes next is
    /// brighter than the ones after it.
    fn block(p: &Painter, r: Rect, col: Color32, near: bool) {
        let (fill, line) = if near { (0.42, 1.) } else { (0.26, 0.72) };
        p.rect_filled(r, 2., col.gamma_multiply(fill));
        p.rect_stroke(
            r,
            2.,
            Stroke::new(1.0_f32, col.lerp_to_gamma(FG, 0.3).gamma_multiply(line)),
            StrokeKind::Inside,
        );
    }

    /// Where the song ends once a suggested section is in it. Every idea counts,
    /// so the timeline holds still while cycling.
    pub(crate) fn end(&self) -> f32 {
        self.preview
            .iter()
            .filter(|v| matches!(v.anchor, Anchor::Arrange { .. }))
            .flat_map(|v| &v.ideas)
            .flat_map(|s| &s.clips)
            .map(|(_, c)| c.end())
            .fold(0., f32::max)
    }

    /// The first beat to scroll to when a requested section arrives off screen.
    pub(crate) fn reveal(&mut self) -> Option<(f32, f32)> {
        if !std::mem::take(&mut self.reveal) {
            return None;
        }
        let clips = &self.idea()?.clips;
        let start = clips.iter().map(|(_, c)| c.start).reduce(f32::min)?;
        let end = clips.iter().map(|(_, c)| c.end()).reduce(f32::max)?;
        Some((start, end))
    }

    /// Notes in the open editor. `grid` is the visible part of its canvas.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn notes(
        &self,
        project: &Project,
        p: &Painter,
        grid: Rect,
        o: Pos2,
        scale: f32,
        row: f32,
        lane: impl Fn(u8) -> i32,
        snap: Option<f32>,
    ) {
        let Some(Suggestion { notes: Some(s), .. }) = self.idea() else {
            return;
        };
        let Some(clip) = project
            .tracks
            .get(s.track)
            .and_then(|t| t.clips.get(s.clip))
        else {
            return;
        };
        let Some(first) = s.notes.first() else { return };
        let col = Self::ink(project, s.track);
        let bar = project.meter.bar_at(clip.start + first.start);
        let near = project.meter.bar_end(bar) - clip.start;
        let place = |n: &Note, i: i32| {
            let width = snap.unwrap_or(n.duration).min(clip.length - n.start) * scale;
            Rect::from_min_size(
                o + vec2(n.start * scale + 1., i as f32 * row + 1.),
                vec2((width - 2.).max(3.), row - 2.),
            )
        };
        for n in s.notes.iter().filter(|n| n.start < clip.length) {
            let i = lane(n.pitch);
            if i < 0 {
                continue;
            }
            let r = place(n, i);
            if p.clip_rect().intersects(r) {
                Self::block(p, r, col, n.start < near);
            }
        }
        // Beside the first new bar, along an edge unless notes are in the way.
        let view = grid.intersect(p.clip_rect()).shrink(4.);
        let x = o.x + (project.meter.bar_start(bar) - clip.start).clamp(0., clip.length) * scale;
        let size = vec2(CONTROL.x.min(view.width()), CONTROL.y);
        let left = (x + 8.).min(view.right() - size.x).max(view.left());
        let ideas = self.preview.iter().flat_map(|v| &v.ideas);
        let taken: Vec<Rect> = ideas
            .filter_map(|s| s.notes.as_ref())
            .flat_map(|s| &s.notes)
            .chain(&clip.notes)
            .filter(|n| n.start < clip.length && lane(n.pitch) >= 0)
            .map(|n| place(n, lane(n.pitch)))
            .filter(|r| r.right() > left && r.left() < left + size.x)
            .collect();
        let (low, high) = (view.bottom() - size.y - 4., view.top() + 4.);
        let mut best = (f32::INFINITY, low);
        for k in 0..64 {
            let y = match k {
                0 => low,
                1 => high,
                _ => low - (k - 1) as f32 * row,
            };
            if y < high {
                break;
            }
            let face = Rect::from_min_size(pos2(left, y), size);
            let covered = taken.iter().filter(|r| r.intersects(face)).count() as f32;
            let cost = covered + if k > 1 { 0.5 } else { 0. };
            if cost < best.0 {
                best = (cost, y);
            }
        }
        self.show(Spot {
            at: pos2(left, best.1),
            pivot: Align2::LEFT_TOP,
            bounds: view,
        });
    }

    /// New clips, and the bars a growing clip would gain.
    pub(crate) fn clips(
        &self,
        project: &Project,
        p: &Painter,
        o: Pos2,
        scale: f32,
        row: f32,
        top: impl Fn(usize) -> Option<f32>,
    ) {
        let Some(s) = self.idea() else { return };
        if let Some(add) = &s.notes
            && let Some(clip) = project
                .tracks
                .get(add.track)
                .and_then(|t| t.clips.get(add.clip))
            && let Some(y) = top(add.track)
        {
            let range = clip
                .notes
                .iter()
                .chain(&add.notes)
                .map(|n| n.pitch)
                .fold((127, 0), |(a, b), n| (a.min(n), b.max(n)));
            let r = Rect::from_min_size(
                o + vec2(clip.start * scale + 1., y + 3.),
                vec2(add.length * scale - 2., row - 6.),
            );
            if add.length > clip.length {
                let grown = r.with_min_x(o.x + clip.end() * scale);
                Self::frame(p, grown, Self::ink(project, add.track), None);
            }
            Self::sketch(p, r, &add.notes, add.length, range, FG.gamma_multiply(0.5));
        }
        if s.clips.is_empty() {
            return;
        }
        let mut area: Option<Rect> = None;
        for (i, c) in &s.clips {
            let Some(y) = top(*i) else { continue };
            let r = Rect::from_min_size(
                o + vec2(c.start * scale + 1., y + 3.),
                vec2((c.length * scale - 2.).max(4.), row - 6.),
            );
            area = Some(area.map_or(r, |a| a.union(r)));
            if !p.clip_rect().intersects(r) {
                continue;
            }
            let col = Self::ink(project, *i);
            Self::frame(p, r, col, Some(&c.name));
            let range = c
                .notes
                .iter()
                .map(|n| n.pitch)
                .fold((127, 0), |(a, b), n| (a.min(n), b.max(n)));
            Self::sketch(p, r, &c.notes, c.length, range, col.gamma_multiply(0.85));
        }
        if let Some(area) = area {
            let view = p.clip_rect();
            let below = area.bottom() + 40. < view.bottom();
            self.show(Spot {
                at: pos2(
                    area.left().max(view.left()) + 6.,
                    if below {
                        area.bottom() + 8.
                    } else {
                        view.bottom() - 8.
                    },
                ),
                pivot: if below {
                    Align2::LEFT_TOP
                } else {
                    Align2::LEFT_BOTTOM
                },
                bounds: view.shrink(4.),
            });
        }
    }

    fn ink(project: &Project, i: usize) -> Color32 {
        let tinted = project.tracks.get(i).and_then(|t| t.tint);
        track_ink(tint(tinted, color(i)))
    }

    fn frame(p: &Painter, r: Rect, col: Color32, name: Option<&str>) {
        p.rect_filled(r, 4., col.gamma_multiply(0.14));
        p.rect_stroke(
            r,
            4.,
            Stroke::new(1.0_f32, col.gamma_multiply(0.7)),
            StrokeKind::Inside,
        );
        if let Some(name) = name
            && r.width() > 34.
        {
            let mut job = text::LayoutJob::simple_singleline(name.into(), bold(11.8), col);
            job.wrap = text::TextWrapping::truncate_at_width(r.width() - 10.);
            let g = p.layout_job(job);
            let height = if r.height() < 47. { 15. } else { 18. };
            p.galley(
                ink_origin(&g, r.left_top() + vec2(5., height / 2.), Align::Min),
                g,
                col,
            );
        }
    }

    /// Miniature notes at the same scale as a clip in the arrangement.
    fn sketch(p: &Painter, r: Rect, notes: &[Note], length: f32, (lo, hi): (u8, u8), col: Color32) {
        let height = if r.height() < 47. { 15. } else { 18. };
        let area = Rect::from_min_max(r.min + vec2(3., height + 3.), r.max - vec2(3., 4.));
        let view = p.clip_rect();
        let step = area.width() / length;
        for n in notes {
            let x = area.left() + n.start * step;
            if x > view.right() || x + n.duration * step < view.left() {
                continue;
            }
            let k = if hi > lo {
                (hi - n.pitch) as f32 / (hi - lo) as f32
            } else {
                0.5
            };
            p.rect_filled(
                Rect::from_min_size(
                    pos2(x, area.top() + (area.height() - 2.) * k),
                    vec2((n.duration * step - 1.).max(2.), 2.1),
                ),
                1.,
                col,
            );
        }
    }

    /// Section markers and lyric lines waiting in the strip above the bar numbers.
    pub(crate) fn label(&self, project: &Project, p: &Painter, o: Pos2, scale: f32, height: f32) {
        let Some(s) = self.idea() else { return };
        if height < 12. {
            return;
        }
        let blanks = s
            .text
            .iter()
            .skip(1)
            .filter_map(|(i, t)| Some((project.cues.get(*i)?.start, t.as_str())));
        let mut rows: Vec<_> = blanks
            .chain(s.cues.iter().map(|c| (c.start, c.text.as_str())))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (k, (start, words)) in rows.iter().enumerate() {
            let end = rows
                .get(k + 1)
                .map_or(MAX_BEATS, |r| r.0)
                .min(start + 2. * project.meter.signature_at(*start).length());
            let r = Rect::from_min_max(
                o + vec2(start * scale + 1., 2.),
                o + vec2(end * scale - 2., height - 1.),
            );
            if !p.clip_rect().intersects(r) {
                continue;
            }
            p.rect_filled(r, 3., PANEL.lerp_to_gamma(ACCENT, 0.1));
            p.rect_stroke(
                r,
                3.,
                Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.5)),
                StrokeKind::Inside,
            );
            let mut job = text::LayoutJob::simple_singleline((*words).into(), bold(12.), DIM);
            job.wrap = text::TextWrapping::truncate_at_width((r.width() - 14.).max(0.));
            let g = p.layout_job(job);
            p.galley(
                ink_origin(&g, r.left_center() + vec2(9., 0.), Align::Min),
                g,
                DIM,
            );
        }
    }

    pub(crate) fn lyric(
        &mut self,
        ui: &Ui,
        body: Rect,
        index: usize,
        out: &text_edit::TextEditOutput,
        draft: &str,
    ) {
        self.caret = true;
        if out.response.changed() {
            self.trigger = Some(Anchor::Lyric(index, out.response.id));
            return;
        }
        let Some(idea) = self.idea() else { return };
        if !matches!(self.preview.as_ref().map(|v| v.anchor), Some(Anchor::Lyric(i, _)) if i == index)
        {
            return;
        }
        let suffix = idea.text.iter().find(|t| t.0 == index).map_or("", |t| &t.1);
        let mut job = text::LayoutJob::default();
        job.wrap.max_width = out.galley.job.wrap.max_width;
        for (words, color, italics) in [(draft, Color32::TRANSPARENT, false), (suffix, DIM, true)] {
            job.append(
                words,
                0.,
                TextFormat {
                    font_id: FontId::proportional(17.),
                    color,
                    italics,
                    ..Default::default()
                },
            );
        }
        let p = ui
            .painter()
            .with_clip_rect(body.intersect(out.text_clip_rect));
        let g = p.layout_job(job);
        let end = out.galley_pos.x + g.rect.right();
        let rows = g.rows.len();
        // The ending starts on the caret's row and may wrap below the field.
        let caret = out.galley.pos_from_cursor(out.galley.end()).top();
        let seen = p.clip_rect();
        let hidden = !suffix.is_empty()
            && (out.galley_pos.y + g.rect.bottom() > seen.bottom() + 1.
                || out.galley_pos.y + caret < seen.top() - 1.);
        p.galley(out.galley_pos, g, DIM);
        // Stay on the line when there is room. Otherwise `lines` places the
        // control, clear of the words and the fields below.
        let cramped = end + CONTROL.x > body.right() || rows > 1;
        self.field.set(Some(Field {
            body,
            index,
            cramped,
            hidden,
        }));
        self.show(Spot {
            at: body.right_center() - vec2(6., 0.),
            pivot: Align2::RIGHT_CENTER,
            bounds: ui.ctx().screen_rect().shrink(4.),
        });
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                out.response.id,
                EventFilter {
                    tab: true,
                    escape: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                },
            )
        });
    }

    /// Every proposed line in full, each at the bar where it would start. They
    /// sit under the lyric when the tray has room, and otherwise open in a card
    /// beside the field, so a short tray never hides one.
    pub(crate) fn lines(&self, ui: &mut Ui, project: &Project) {
        let Some(field) = self.field.take() else {
            return;
        };
        let (Some(s), Some(cue)) = (self.idea(), project.cues.get(field.index)) else {
            return;
        };
        let place = |start: f32| {
            let (bar, beat, _) = project.meter.parts(start);
            format!("{bar}.{beat}")
        };
        let mut next: Vec<_> = s
            .text
            .iter()
            .filter(|(i, _)| *i != field.index)
            .filter_map(|(i, t)| Some((project.cues.get(*i)?.start, t.as_str())))
            .chain(s.cues.iter().map(|c| (c.start, c.text.as_str())))
            .collect();
        next.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut rows: Vec<(String, String)> = vec![];
        if field.hidden {
            // The ending runs out of the field, so spell the line out here.
            let suffix = s.text.iter().find(|t| t.0 == field.index);
            let line = cue.text.rsplit('\n').next().unwrap_or("");
            let line = format!("{line}{}", suffix.map_or("", |t| &t.1));
            for (k, part) in line.split('\n').enumerate() {
                let label = if k == 0 {
                    place(cue.start)
                } else {
                    String::new()
                };
                rows.push((label, part.trim_start().into()));
            }
        }
        for (start, words) in next {
            for (k, part) in words.split('\n').enumerate() {
                let label = if k == 0 { place(start) } else { String::new() };
                rows.push((label, part.into()));
            }
        }
        if rows.is_empty() && !field.cramped {
            return;
        }
        let layout = |width: f32| -> Vec<(String, Arc<Galley>)> {
            let wrap = (width - LINE_START - 8.).max(80.);
            rows.iter()
                .map(|(label, words)| {
                    let format = TextFormat {
                        font_id: FontId::proportional(15.),
                        color: DIM,
                        italics: true,
                        ..Default::default()
                    };
                    let mut job = text::LayoutJob::single_section(words.clone(), format);
                    job.wrap.max_width = wrap;
                    (label.clone(), ui.painter().layout_job(job))
                })
                .collect()
        };
        let tall = |rows: &[(String, Arc<Galley>)]| -> f32 {
            rows.iter().map(|(_, g)| line_height(g)).sum()
        };

        let clip = ui.clip_rect();
        let control = if field.cramped { CONTROL.y } else { 4. };
        let width = ui.available_width();
        let listed = layout(width);
        let need = control + tall(&listed) + ui.spacing().item_spacing.y * 2.;
        if !field.hidden && ui.cursor().top() + need <= clip.bottom() {
            if field.cramped {
                let (r, _) = ui.allocate_exact_size(vec2(width, CONTROL.y), Sense::hover());
                self.show(Spot {
                    at: r.left_center(),
                    pivot: Align2::LEFT_CENTER,
                    bounds: clip,
                });
            } else {
                ui.add_space(control);
            }
            let (r, _) = ui.allocate_exact_size(vec2(width, tall(&listed)), Sense::hover());
            draw_lines(ui.painter(), r, listed);
            return;
        }

        // Use the taller side of the field, and the whole window when the lines
        // are too long for the width of the field.
        let screen = ui.ctx().screen_rect().shrink(8.);
        let body = field.body.intersect(clip);
        let body = if body.is_positive() { body } else { clip };
        let above = body.top() - 6. - screen.top();
        let below = screen.bottom() - body.bottom() - 6.;
        let pad = 9.;
        let frame = pad * 2. + CONTROL.y;
        let narrow = body.width().max(CONTROL.x + pad * 2.).min(screen.width());
        let mut width = narrow - pad * 2.;
        let mut listed = layout(width);
        if frame + tall(&listed) > above.max(below) {
            width = screen.width() - pad * 2.;
            listed = layout(width);
        }
        let full = tall(&listed);
        let up = frame + full <= above || above >= below;
        let room = if up { above } else { below };
        let height = full.min((room - frame).max(24.));
        let size = vec2(width + pad * 2., height + frame);
        let top = if up {
            body.top() - 6. - size.y
        } else {
            body.bottom() + 6.
        };
        let left = body.left().min(screen.right() - size.x).max(screen.left());
        let card = Rect::from_min_size(pos2(left, top.max(screen.top())), size);
        self.lyric_card.set(Some(card));
        Area::new(Id::new("suggested lines"))
            // Over the panels and under the control.
            .order(Order::Middle)
            .fixed_pos(card.min)
            .default_size(card.size())
            .movable(false)
            .constrain(false)
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                ui.allocate_rect(card, Sense::hover());
                let p = ui.painter();
                p.rect_filled(card, 8., PANEL);
                p.rect_stroke(card, 8., Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
                let inner = card.shrink(pad);
                let list = inner.with_max_y(inner.top() + height);
                if full <= height + 0.5 {
                    draw_lines(p, list, listed);
                } else {
                    // Only a passage longer than the window needs to scroll.
                    let mut page = ui.new_child(UiBuilder::new().max_rect(list));
                    ScrollArea::vertical()
                        .id_salt("suggested lines")
                        .auto_shrink(false)
                        .show(&mut page, |ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(width, full), Sense::hover());
                            draw_lines(ui.painter(), r, listed);
                        });
                }
            });
        self.show(Spot {
            at: card.left_bottom() + vec2(pad, -pad),
            pivot: Align2::LEFT_BOTTOM,
            bounds: screen,
        });
    }

    /// Name the suggestion and its keys, with buttons for the same actions.
    pub(super) fn control(
        &mut self,
        ctx: &Context,
        project: &Project,
        producer: &Producer,
    ) -> Option<Press> {
        self.pill = None;
        let spot = self.spot.take()?;
        let (idx, total) = self.count();
        let idea = self.idea()?.clone();
        let bars = idea.bars(project);
        let name = match bars {
            0 => idea.title.clone(),
            1 => format!("{} · 1 bar", idea.title),
            n => format!("{} · {n} bars", idea.title),
        };
        let mut tracks: Vec<usize> = idea.clips.iter().map(|(i, _)| *i).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let learned = self.accepted >= 4 || spot.bounds.width() < 390.;
        let listening = self.listen_origin.is_some();
        let mut press = None;
        let area = Area::new(Id::new("suggestion"))
            .order(Order::Foreground)
            .pivot(spot.pivot)
            .fixed_pos(spot.at)
            .constrain_to(spot.bounds)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(PANEL.gamma_multiply(0.94))
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(7.)
                    .inner_margin(Margin::symmetric(5, 3))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.horizontal(|ui| {
                            let (r, hit) = ui.allocate_exact_size(vec2(28., 24.), Sense::CLICK);
                            let face = key_face(ui.painter(), r, &hit, RAISED, listening);
                            icon(
                                ui.painter(),
                                face.center(),
                                if listening { Icon::Stop } else { Icon::Play },
                                if listening { FG } else { MINT },
                            );
                            let tip = if listening {
                                "Stop preview"
                            } else if bars == 0 {
                                "Play the backing track for these lines"
                            } else {
                                "Hear this idea in the mix"
                            };
                            if hit
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(Command::IdeaListen.tip(tip, producer))
                                .clicked()
                            {
                                press = Some(Press::Listen);
                            }
                            let tab = if learned { "Tab" } else { "Tab to accept" };
                            if word(ui, tab, true, FG)
                                .on_hover_text("Accept everything shown")
                                .clicked()
                            {
                                press = Some(Press::Accept);
                            }
                            if total > 1 {
                                if word(ui, "‹", true, DIM)
                                    .on_hover_text(Command::IdeaBack.tip("Previous idea", producer))
                                    .clicked()
                                {
                                    press = Some(Press::Prev);
                                }
                                word(ui, &format!("{}/{total}", idx + 1), false, DIM);
                                if word(ui, "›", true, DIM)
                                    .on_hover_text(Command::IdeaOn.tip("Next idea", producer))
                                    .clicked()
                                {
                                    press = Some(Press::Next);
                                }
                            }
                            word(ui, &name, false, DIM).on_hover_text(if bars > 0 {
                                shortcut!("", "Right", " takes one bar at a time. Esc dismisses.")
                            } else {
                                shortcut!("", "Right", " takes one word at a time. Esc dismisses.")
                            });
                            if tracks.len() > 1 {
                                for &ti in tracks.iter().take(4) {
                                    if let Some(t) = project.tracks.get(ti) {
                                        let col = Self::ink(project, ti);
                                        if word(ui, &t.name, true, col)
                                            .on_hover_text(format!(
                                                "Inspect {} in Editor before accepting",
                                                t.name
                                            ))
                                            .clicked()
                                        {
                                            press = Some(Press::Track(ti));
                                        }
                                    }
                                }
                            }
                        });
                    });
            });
        self.pill = Some(area.response.rect);
        press
    }
}

fn line_height(g: &Galley) -> f32 {
    (g.size().y + 6.).max(23.)
}

/// Lyric lines under each other, wrapped in full, with their place in the song.
fn draw_lines(p: &Painter, r: Rect, rows: Vec<(String, Arc<Galley>)>) {
    let mut y = r.top();
    for (label, g) in rows {
        let height = line_height(&g);
        let at = pos2(r.left() + LINE_START, y + (height - g.size().y) / 2.);
        let first = g.size().y / g.rows.len().max(1) as f32;
        anchored_text(
            p,
            pos2(r.left() + 9., at.y + first / 2.),
            Align::Min,
            &label,
            bold(12.),
            DIM.gamma_multiply(0.75),
        );
        p.galley(at, g, DIM);
        y += height;
    }
}

/// One run of text in the control, aligned by its visible ink.
fn word(ui: &mut Ui, label: &str, key: bool, color: Color32) -> Response {
    let font = if key {
        bold(12.)
    } else {
        FontId::proportional(12.)
    };
    let g = ui.painter().layout_no_wrap(label.into(), font, color);
    let size = vec2(g.mesh_bounds.width() + if key { 18. } else { 10. }, 26.);
    // Without a focus stop, Tab always reaches the suggestion.
    let sense = if key { Sense::CLICK } else { Sense::hover() };
    let (r, hit) = ui.allocate_exact_size(size, sense);
    let p = ui.painter();
    let face = if key {
        key_face(p, r, &hit, RAISED, false)
    } else {
        r.shrink2(vec2(0., 1.))
    };
    p.galley(ink_origin(&g, face.center(), Align::Center), g, color);
    if key {
        hit.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        hit
    }
}
