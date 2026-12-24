//! Paint clip contents and selection outlines in arrangement coordinates.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum ClipState {
    Normal,
    Selected,
}

/// Returns whether the whole name shows, so the caller can offer it on hover.
pub(super) fn draw_clip(
    p: &Painter,
    r: Rect,
    c: &Clip,
    project: &Project,
    col: Color32,
    state: ClipState,
    muted: bool,
) -> bool {
    if !p.clip_rect().intersects(r) {
        return true;
    }
    let selected = matches!(state, ClipState::Selected);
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
    let p = &p.with_clip_rect(p.clip_rect().intersect(r));
    // A clip too narrow for a header still shows its sound, over its full height.
    let height = match (r.width(), r.height()) {
        (..8., _) => 0.,
        (_, ..47.) => 15.,
        _ => 18.,
    };
    let named = height > 0. && header(p, r, height, c, col);
    let side = if height > 0. { 3. } else { 1. };
    let area = Rect::from_min_max(r.min + vec2(side, height + 3.), r.max - vec2(side, 4.));
    let col = col.lerp_to_gamma(FG, if selected { 0.7 } else { 0.5 });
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
        let (start, beats) = (f64::from(c.start), f64::from(c.length));
        let duration = clock.span(start, c.end() as f64);
        let time = |x: f32| clock.span(start, start + f64::from(x / area.width()) * beats);
        let boost = s.boost();
        let mut last = None;
        wave_paint::wave(p, area, col, |x| {
            // Each column starts where the one before it ended.
            let from = match last {
                Some((end, at)) if end == x.start => at,
                _ => time(x.start),
            };
            let to = time(x.end);
            last = Some((x.end, to));
            recording.peak(from, to, duration) * boost
        });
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
    named
}

/// The colored cap with the clip's name. Returns whether the whole name fits.
fn header(p: &Painter, r: Rect, height: f32, c: &Clip, col: Color32) -> bool {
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
    // Keep the rounded cap uninterrupted. Reserve badge space before laying out
    // the name so the preview stays readable even on linked or very short clips.
    let ink = readable_on(col);
    let mut title = head.shrink2(vec2(5., 0.));
    if c.link.is_some() && title.width() >= 18. {
        for dx in [5., 11.] {
            p.rect_stroke(
                Rect::from_center_size(title.left_center() + vec2(dx, 0.), vec2(9., 6.)),
                3.,
                Stroke::new(1.6_f32, ink),
                StrokeKind::Inside,
            );
        }
        title.min.x += 19.;
    }
    let layout = |name: String| {
        let mut job = eframe::egui::text::LayoutJob::simple_singleline(name, bold(11.8), ink);
        job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(title.width().max(1.));
        p.layout_job(job)
    };
    let label = layout(c.name.clone());
    if label.elided && is_chord(&c.name) {
        // The short spelling is the same chord. Without room for it nothing shows.
        let short = layout(short_chord(&c.name));
        if !short.elided {
            let origin = ink_origin(&short, title.left_center(), Align::Min);
            p.galley(origin, short, ink);
        }
        return false;
    }
    if !label.elided || label.rows[0].glyphs.len() > 3 {
        p.galley(
            ink_origin(&label, title.left_center(), Align::Min),
            label.clone(),
            ink,
        );
    }
    !label.elided
}

/// "Dbmaj9" cut to "Dbm…" reads as another chord, so a chord shows whole or not at all.
fn is_chord(name: &str) -> bool {
    let Some(mut rest) = name
        .trim()
        .strip_prefix(['A', 'B', 'C', 'D', 'E', 'F', 'G'])
    else {
        return false;
    };
    const PARTS: [&str; 22] = [
        "maj", "min", "dim", "aug", "sus", "add", "alt", "omit", "no", "m", "M", "b", "#", "♭",
        "♯", "+", "-", "(", ")", "°", "ø", "△",
    ];
    while !rest.is_empty() {
        rest = if let Some(end) = PARTS.iter().find_map(|part| rest.strip_prefix(part)) {
            end
        } else if let Some(end) = rest.strip_prefix(|c: char| c.is_ascii_digit()) {
            end
        } else if let Some(bass) = rest.strip_prefix('/') {
            bass.strip_prefix(|c: char| c.is_ascii_uppercase())
                .unwrap_or(bass)
        } else {
            return false;
        };
    }
    true
}

/// The spelling lead sheets use, without the bass note's slash lost.
fn short_chord(name: &str) -> String {
    name.trim()
        .replace("maj", "△")
        .replace("min", "m")
        .replace("dim", "°")
        .replace("aug", "+")
}

#[cfg(test)]
#[test]
fn short_clips_drop_a_name_before_it_misleads() {
    for name in ["Dbmaj9", "Abmaj7/C", "Eb6/9", "Fm9", "C7sus", "G", "F#m7b5"] {
        assert!(is_chord(name), "{name}");
    }
    for name in [
        "Call",
        "Backbeat",
        "Bass",
        "Drop",
        "Chorus",
        "Acoustic guitar",
        "Pulse",
    ] {
        assert!(!is_chord(name), "{name}");
    }
    let ctx = Context::default();
    crate::skin::theme(&ctx);
    let _ = ctx.run(RawInput::default(), |_| {});
    let project = Project::demo();
    for (name, width, expected) in [
        ("Backbeat", 90., Some("Backbeat")),
        ("Backbeat", 24., None),
        ("Dbmaj9", 90., Some("Dbmaj9")),
        ("Dbmaj9", 45., Some("Db△9")),
        ("Dbmaj9", 24., None),
    ] {
        let clip = Clip::new(name, 0., 4.);
        let mut whole = false;
        let out = ctx.run(RawInput::default(), |ctx| {
            let r = Rect::from_min_size(pos2(10., 10.), vec2(width, 48.));
            let p = ctx.debug_painter();
            whole = draw_clip(&p, r, &clip, &project, MINT, ClipState::Normal, false);
        });
        let shown = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        });
        assert_eq!(shown.as_deref(), expected, "{name} at {width}");
        assert_eq!(whole, expected == Some(name));
    }
}
