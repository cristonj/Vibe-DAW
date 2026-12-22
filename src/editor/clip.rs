//! Paint clip contents and selection outlines in arrangement coordinates.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum ClipState {
    Normal,
    Selected,
    Draft(Id),
}

pub(super) fn draw_clip(
    p: &Painter,
    r: Rect,
    c: &Clip,
    project: &Project,
    col: Color32,
    state: ClipState,
    muted: bool,
) {
    if !p.clip_rect().intersects(r) {
        return;
    }
    let selected = matches!(state, ClipState::Selected);
    let draft = matches!(state, ClipState::Draft(_));
    let col = if muted {
        DIM
    } else if draft {
        VIOLET
    } else {
        col
    };
    let strength = if muted {
        0.10
    } else if draft {
        0.20
    } else if selected {
        0.50
    } else {
        0.30
    };
    let outline = if selected {
        ACCENT
    } else if draft {
        col
    } else {
        shade(col, 0.5)
    };
    let radius = CornerRadius {
        nw: 4,
        ne: 4,
        sw: 2,
        se: 2,
    };
    p.rect_filled(r, radius, shade(col, strength));
    p.rect_stroke(
        r,
        radius,
        Stroke::new(if selected { 1.8_f32 } else { 1.0_f32 }, outline),
        StrokeKind::Inside,
    );
    if r.width() < 8. {
        return;
    }
    let p = &p.with_clip_rect(p.clip_rect().intersect(r));
    let height = if r.height() < 47. { 15. } else { 18. };
    let head = Rect::from_min_size(r.min, vec2(r.width(), height));
    if let ClipState::Draft(id) = state
        && !muted
    {
        brand_face(p, id, head, 4., true, 0.13);
    } else {
        p.rect_filled(
            head,
            CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            },
            col,
        );
    }
    // Keep the rounded cap uninterrupted. Reserve badge space before laying out
    // the name so the preview stays readable even on linked or very short clips.
    let ink = if !draft && Rgba::from(col).intensity() < 0.19 {
        FG
    } else {
        BASE
    };
    let mut title = head.shrink2(vec2(5., 0.));
    if draft {
        if head.width() >= 90. {
            let tag = p.layout_no_wrap("Draft".into(), bold(10.), FG);
            let width = tag.size().x + 10.;
            let badge = Rect::from_center_size(
                title.right_center() - vec2(width / 2., 0.),
                vec2(width, height - 3.),
            );
            p.rect_filled(badge, 3., BASE.gamma_multiply(0.83));
            p.galley(ink_origin(&tag, badge.center(), Align::Center), tag, FG);
            title.max.x = badge.left() - 4.;
        } else if head.width() >= 14. {
            p.circle_filled(head.right_center() - vec2(7., 0.), 2.5, BASE);
            title.max.x = head.right() - 13.;
        }
    }
    if c.link.is_some() && title.width() >= 18. {
        for dx in [5., 11.] {
            p.rect_stroke(
                Rect::from_center_size(title.left_center() + vec2(dx, 0.), vec2(9., 6.)),
                3.,
                Stroke::new(1.3_f32, ink),
                StrokeKind::Inside,
            );
        }
        title.min.x += 19.;
    }
    if title.width() >= 12. {
        let mut job =
            eframe::egui::text::LayoutJob::simple_singleline(c.name.clone(), bold(11.8), ink);
        job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(title.width());
        let label = p.layout_job(job);
        p.galley(
            ink_origin(&label, title.left_center(), Align::Min),
            label,
            ink,
        );
    }
    let area = Rect::from_min_max(r.min + vec2(3., height + 3.), r.max - vec2(3., 4.));
    let col = col.lerp_to_gamma(FG, if selected { 0.65 } else { 0.32 });
    if let Some(s) = c.sample.and_then(|i| project.samples.get(i)) {
        let clock = project.clock();
        let data = crate::dsp::stretch::ready(s, c, &clock).unwrap_or_else(|| {
            crate::dsp::stretch::Prepared {
                sample: s.clone(),
                offset: c.offset.into(),
                reversed: false,
                looped: None,
            }
        });
        let recording = crate::audio::Recording::prepared(data, c);
        let pixels = area.width().ceil() as usize;
        let first = (p.clip_rect().left() - area.left()).max(0.) as usize;
        let last = ((p.clip_rect().right() - area.left()).ceil() as usize).min(pixels);
        let duration = clock.span(c.start as f64, c.end() as f64);
        let time = |i: usize| {
            clock.span(
                c.start as f64,
                c.start as f64 + i as f64 * c.length as f64 / pixels as f64,
            )
        };
        let mut from = time(first);
        for i in first..last {
            let to = time(i + 1);
            let peak = recording.peak(from, to, duration).min(1.);
            from = to;
            let x = area.left() + i as f32 * area.width() / pixels as f32;
            let amp = area.height() * 0.5 * peak;
            line(
                p,
                pos2(x, area.center().y - amp),
                pos2(x, area.center().y + amp),
                col,
            )
        }
    } else if !c.notes.is_empty() {
        let step = area.width() / c.length;
        let start = (p.clip_rect().left() - area.left() - 2.) / step;
        let end = (p.clip_rect().right() - area.left()) / step;
        let ((lo, hi), visible) = if c.notes.len() >= 512 {
            let index = super::roll::expression::Index::cached(p.ctx(), c);
            (index.pitches, index.visible(start, end, 0.))
        } else {
            let pitches = c.notes.iter().fold((127u8, 0u8), |(lo, hi), n| {
                (lo.min(n.pitch), hi.max(n.pitch))
            });
            (pitches, 0..c.notes.len())
        };
        for n in &c.notes[visible] {
            if n.start > end || n.start + n.duration < start {
                continue;
            }
            let x = area.left() + step * n.start;
            let y = area.top()
                + (area.height() - 2.)
                    * if hi == lo {
                        0.5
                    } else {
                        (hi - n.pitch) as f32 / (hi - lo) as f32
                    };
            p.rect_filled(
                Rect::from_min_size(
                    pos2(x, y),
                    vec2((n.duration * area.width() / c.length - 1.).max(2.), 2.1),
                ),
                1.,
                col,
            );
        }
    }
}
