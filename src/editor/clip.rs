//! Paint clip contents and selection outlines in arrangement coordinates.

use super::*;

pub(super) fn draw_clip(
    p: &Painter,
    r: Rect,
    c: &Clip,
    project: &Project,
    col: Color32,
    selected: bool,
    muted: bool,
) {
    if !p.clip_rect().intersects(r) {
        return;
    }
    let col = if muted { DIM } else { col };
    let strength = if muted {
        0.10
    } else if selected {
        0.50
    } else {
        0.30
    };
    let outline = if selected { ACCENT } else { shade(col, 0.5) };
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
    let name = if c.link.is_some() {
        for dx in [6., 12.] {
            p.rect_stroke(
                Rect::from_center_size(head.left_center() + vec2(dx + 3., 0.), vec2(9., 6.)),
                3.,
                Stroke::new(1.3_f32, BASE),
                StrokeKind::Inside,
            );
        }
        format!("      {}", c.name)
    } else {
        c.name.clone()
    };
    let label = p.layout_no_wrap(name, bold(11.8), BASE);
    p.galley(
        ink_origin(&label, head.left_center() + vec2(6., 0.), Align::Min),
        label,
        BASE,
    );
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
        for i in first..last {
            let time = |i: usize| {
                clock.span(
                    c.start as f64,
                    c.start as f64 + i as f64 * c.length as f64 / pixels as f64,
                )
            };
            let peak = recording.peak(time(i), time(i + 1), duration).min(1.);
            let x = area.left() + i as f32 * area.width() / pixels as f32;
            let amp = area.height() * 0.5 * peak;
            line(
                p,
                pos2(x, area.center().y - amp),
                pos2(x, area.center().y + amp),
                col,
            )
        }
    } else {
        let lo = c.notes.iter().map(|n| n.pitch).min().unwrap_or(0);
        let hi = c.notes.iter().map(|n| n.pitch).max().unwrap_or(127);
        let step = area.width() / c.length;
        let start = (p.clip_rect().left() - area.left() - 2.) / step;
        let end = (p.clip_rect().right() - area.left()) / step;
        for n in &c.notes {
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
