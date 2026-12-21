//! Draw the pending suggestion over the piano roll, drum grid, arrangement,
//! marker strip and lyric editor. Nothing here takes part in hit testing except
//! the small control that names the suggestion.
use super::*;
use crate::suggest::Suggestion;

/// Where the control sits: a point, which corner of it, and its bounds.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    at: Pos2,
    pivot: Align2,
    bounds: Rect,
}

/// Room set aside for the control before its text is laid out.
const CONTROL: Vec2 = vec2(440., 34.);

pub(super) enum Press {
    Accept,
    Cycle(isize),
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
        // Every idea counts, so the control holds still while cycling.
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
        p.galley(out.galley_pos, g, DIM);
        // Stay on the line when there is room. Otherwise `lines` gives the
        // control a row of its own, clear of the fields below.
        let view = ui.ctx().screen_rect().shrink(4.);
        let spot = if end + 330. < body.right() {
            Spot {
                at: body.right_center() - vec2(6., 0.),
                pivot: Align2::RIGHT_CENTER,
                bounds: view,
            }
        } else {
            self.below.set(true);
            Spot {
                at: body.right_bottom() + vec2(-6., 6.),
                pivot: Align2::RIGHT_TOP,
                bounds: view,
            }
        };
        self.show(spot);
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

    /// The lines after this one, each at the bar where it would start.
    pub(crate) fn lines(&self, ui: &mut Ui, project: &Project) {
        let below = self.below.replace(false);
        let Some(s) = self.idea() else { return };
        if !matches!(
            self.preview.as_ref().map(|v| v.anchor),
            Some(Anchor::Lyric(..))
        ) {
            return;
        }
        let mut rows: Vec<_> = s
            .text
            .iter()
            .skip(1)
            .filter_map(|(i, t)| Some((project.cues.get(*i)?.start, t.as_str())))
            .chain(s.cues.iter().map(|c| (c.start, c.text.as_str())))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        if below {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::hover());
            self.show(Spot {
                at: r.left_center(),
                pivot: Align2::LEFT_CENTER,
                bounds: ui.clip_rect(),
            });
        } else if !rows.is_empty() {
            ui.add_space(4.);
        }
        for (start, words) in rows {
            let (bar, beat, _) = project.meter.parts(start);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 23.), Sense::hover());
            let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
            anchored_text(
                &p,
                r.left_center() + vec2(9., 0.),
                Align::Min,
                &format!("{bar}.{beat}"),
                bold(12.),
                DIM.gamma_multiply(0.75),
            );
            let mut job = text::LayoutJob::default();
            job.append(
                words,
                0.,
                TextFormat {
                    font_id: FontId::proportional(15.),
                    color: DIM,
                    italics: true,
                    ..Default::default()
                },
            );
            let g = p.layout_job(job);
            p.galley(
                ink_origin(&g, r.left_center() + vec2(52., 0.), Align::Min),
                g,
                DIM,
            );
        }
    }

    /// Name the suggestion and its keys, with buttons for the same actions.
    pub(super) fn control(&mut self, ctx: &Context, project: &Project) -> Option<Press> {
        self.pill = None;
        let spot = self.spot.take()?;
        let v = self.preview.as_ref()?;
        let idea = v.ideas.get(v.index)?;
        let bars = idea.bars(project);
        let name = match bars {
            0 => idea.title.clone(),
            1 => format!("{} · 1 bar", idea.title),
            n => format!("{} · {n} bars", idea.title),
        };
        let (index, count) = (v.index, v.ideas.len());
        let learned = self.accepted >= 4;
        let mut press = None;
        let area = Area::new(Id::new("suggestion"))
            .order(Order::Foreground)
            .pivot(spot.pivot)
            .fixed_pos(spot.at)
            .constrain_to(spot.bounds)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(6.)
                    .inner_margin(Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        ui.horizontal(|ui| {
                            let tab = if learned { "Tab" } else { "Tab to accept" };
                            if word(ui, tab, true, FG)
                                .on_hover_text("Accept everything shown")
                                .clicked()
                            {
                                press = Some(Press::Accept);
                            }
                            word(ui, &name, false, DIM).on_hover_text(if bars > 0 {
                                "Ctrl+Right takes one bar at a time. Esc dismisses."
                            } else {
                                "Ctrl+Right takes one word at a time. Esc dismisses."
                            });
                            if count > 1 {
                                for (icon, by, tip) in [
                                    ("‹", -1, "Previous idea  Alt+Up"),
                                    ("", 0, ""),
                                    ("›", 1, "Next idea  Alt+Down"),
                                ] {
                                    if by == 0 {
                                        word(ui, &format!("{}/{count}", index + 1), false, DIM);
                                    } else if word(ui, icon, true, FG).on_hover_text(tip).clicked()
                                    {
                                        press = Some(Press::Cycle(by));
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

/// One run of text in the control, aligned by its visible ink.
fn word(ui: &mut Ui, label: &str, key: bool, color: Color32) -> Response {
    let font = if key {
        bold(12.)
    } else {
        FontId::proportional(12.)
    };
    let g = ui.painter().layout_no_wrap(label.into(), font, color);
    let size = vec2(
        (g.mesh_bounds.width() + 12.).max(if key { 20. } else { 0. }),
        20.,
    );
    // Without a focus stop, Tab always reaches the suggestion.
    let sense = if key { Sense::CLICK } else { Sense::hover() };
    let (r, hit) = ui.allocate_exact_size(size, sense);
    let p = ui.painter();
    if key {
        let fill = if hit.hovered() { BORDER } else { RAISED };
        p.rect_filled(r, 4., fill);
    }
    p.galley(ink_origin(&g, r.center(), Align::Center), g, color);
    if key {
        hit.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        hit
    }
}
