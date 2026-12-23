//! One waveform for the arrangement and the audio editor.

use super::*;
use std::ops::Range;

/// Fill `area` with touching columns, one for each physical pixel. Every edge is
/// on the pixel grid, so no display scale leaves a gap or a half-covered stripe.
/// `peak` returns the level, 0 to 1, between two offsets from the left of `area`.
pub(super) fn wave(
    p: &Painter,
    area: Rect,
    color: Color32,
    mut peak: impl FnMut(Range<f32>) -> f32,
) {
    let seen = p.clip_rect().intersect(area);
    if !seen.is_positive() {
        return;
    }
    let dot = 1. / p.pixels_per_point();
    let snap = |v: f32| (v / dot).round() * dot;
    // The columns keep their place in the sound while the lanes scroll. Rounding
    // each end on its own made quiet recordings shimmer.
    let (left, middle) = (snap(area.left()), snap(area.center().y));
    let count = ((area.width() / dot).round() as usize).max(1);
    let first = ((seen.left() - left) / dot).floor().max(0.) as usize;
    let last = (((seen.right() - left) / dot).ceil().max(0.) as usize).min(count);
    let mut mesh = Mesh::default();
    for i in first..last {
        let level = peak(i as f32 * dot..(i + 1) as f32 * dot).clamp(0., 1.);
        let amp = (area.height() * 0.5 * level / dot).round().max(0.5) * dot;
        let x = |i: usize| left + i as f32 * dot;
        mesh.add_colored_rect(
            Rect::from_x_y_ranges(x(i)..=x(i + 1), middle - amp..=middle + amp),
            color,
        );
    }
    p.add(mesh);
}

#[cfg(test)]
#[test]
fn columns_touch_and_land_on_whole_pixels() {
    for scale in [1., 1.25, 1.5, 2.] {
        let ctx = Context::default();
        ctx.set_pixels_per_point(scale);
        let _ = ctx.run(RawInput::default(), |_| {});
        let out = ctx.run(RawInput::default(), |ctx| {
            let area = Rect::from_min_size(pos2(10.3, 20.7), vec2(90.4, 40.));
            wave(&ctx.debug_painter(), area, MINT, |r| r.start / 90.4);
        });
        let mesh = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Mesh(m) => Some(m),
                _ => None,
            })
            .unwrap();
        let columns: Vec<_> = mesh
            .vertices
            .chunks(4)
            .map(|v| (v[0].pos.x, v[3].pos.x))
            .collect();
        assert_eq!(columns.len(), (90.4 * scale).round() as usize);
        for pair in columns.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
        for (a, b) in columns {
            assert!(((a * scale).round() - a * scale).abs() < 1e-3);
            assert!(((b - a) * scale - 1.).abs() < 1e-3);
        }
    }
}
