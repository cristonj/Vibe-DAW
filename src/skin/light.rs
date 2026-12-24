//! The logo's light, pointing at things: an outline that draws itself, the
//! trail that brings it there, a dimmed window around it and a tick at the end.
use super::*;
use eframe::egui::*;

/// One set of timings, so every part moves as one. In seconds.
pub const TRAVEL: f32 = 0.34;
pub const DRAW: f32 = 0.42;
pub const TICK: f32 = 0.55;

/// Fast at first, then settling.
pub fn arrive(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}
/// Slow at both ends.
pub fn glide(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Points around a rounded box from the middle of its top edge, each with the
/// direction out of the box and how far around it is.
fn around(r: Rect, radius: f32) -> Vec<(Pos2, Vec2, f32)> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let radius = radius.clamp(0., r.size().min_elem() * 0.5);
    let core = r.shrink(radius);
    let corners = [
        (core.right_top(), -FRAC_PI_2),
        (core.right_bottom(), 0.),
        (core.left_bottom(), FRAC_PI_2),
        (core.left_top(), PI),
    ];
    let mut path = vec![(r.center_top(), vec2(0., -1.))];
    let mut to = |at: Pos2, out: Vec2| {
        // Long edges need points between their ends for the color to change.
        let (from, _) = path[path.len() - 1];
        let steps = ((at - from).length() / 24.).ceil().max(1.) as usize;
        for i in 1..=steps {
            path.push((from.lerp(at, i as f32 / steps as f32), out));
        }
    };
    for (middle, angle) in corners {
        for i in 0..=6 {
            let out = Vec2::angled(angle + FRAC_PI_2 * i as f32 / 6.);
            to(middle + out * radius, out);
        }
    }
    to(r.center_top(), vec2(0., -1.));
    let mut gone = 0.;
    let mut last = r.center_top();
    let mut all: Vec<_> = path
        .into_iter()
        .map(|(at, out)| {
            gone += (at - last).length();
            last = at;
            (at, out, gone)
        })
        .collect();
    for p in &mut all {
        p.2 /= gone.max(1e-3);
    }
    all
}
fn lit(at: Pos2, r: Rect, drift: f32) -> Color32 {
    // The same slant and drift as the logo, whatever the shape.
    let x = (at.x - r.left()) / r.width().max(1.);
    let y = (at.y - r.top()) / r.height().max(1.);
    brand((0.75 * x + 0.25 * y - drift).abs()).lerp_to_gamma(FG, 0.12)
}

/// The outline around something. `drawn` is how much of it is there, from both
/// sides of the top, and `strength` how bright its glow is.
pub fn outline(p: &Painter, r: Rect, radius: f32, drawn: f32, strength: f32, alpha: f32) {
    if !r.is_positive() || alpha <= 0. {
        return;
    }
    let drift = brand_phase(p.ctx(), Id::new("wordmark"));
    let dot = 1. / p.pixels_per_point();
    let rings = [
        (-1.5 - dot, 0.),
        (-1.5, 1.),
        (0.5, 1.),
        (0.5 + dot, 0.42 * strength),
        (4., 0.2 * strength),
        (12., 0.),
    ];
    let mut mesh = Mesh::default();
    let path = around(r, radius);
    let mut joined = false;
    for (at, out, way) in path {
        // Both ends run from the top and meet at the foot.
        let from_top = 2. * way.min(1. - way);
        let edge = ((drawn * 1.08 - from_top) / 0.08).clamp(0., 1.);
        if edge <= 0. {
            joined = false;
            continue;
        }
        let ink = lit(at, r, drift);
        let n = mesh.vertices.len() as u32;
        for (reach, a) in rings {
            mesh.colored_vertex(at + out * reach, ink.gamma_multiply(a * edge * alpha));
        }
        if joined {
            let k = rings.len() as u32;
            for j in 1..k {
                mesh.add_triangle(n - k + j - 1, n - k + j, n + j);
                mesh.add_triangle(n - k + j - 1, n + j, n + j - 1);
            }
        }
        joined = true;
    }
    p.add(mesh);
}

/// Darkens the window around a few boxes.
pub fn dim_around(p: &Painter, screen: Rect, holes: &[Rect], alpha: f32) {
    if alpha <= 0. {
        return;
    }
    let ink = Color32::from_black_alpha((alpha * 255.) as u8);
    let edges = |ends: [f32; 2], cut: Vec<f32>| {
        let mut all: Vec<f32> = cut
            .into_iter()
            .map(|v| v.clamp(ends[0], ends[1]))
            .chain(ends)
            .collect();
        all.sort_by(f32::total_cmp);
        all.dedup();
        all
    };
    let xs = edges(
        [screen.left(), screen.right()],
        holes.iter().flat_map(|h| [h.left(), h.right()]).collect(),
    );
    let ys = edges(
        [screen.top(), screen.bottom()],
        holes.iter().flat_map(|h| [h.top(), h.bottom()]).collect(),
    );
    let mut mesh = Mesh::default();
    for y in ys.windows(2) {
        // Cells in a row that stay dark are one box, so no seams show.
        let mut from = None;
        for x in xs.windows(2) {
            let mid = pos2((x[0] + x[1]) * 0.5, (y[0] + y[1]) * 0.5);
            let dark = !holes.iter().any(|h| h.contains(mid));
            if dark && from.is_none() {
                from = Some(x[0]);
            }
            if !dark && let Some(start) = from.take() {
                mesh.add_colored_rect(Rect::from_x_y_ranges(start..=x[0], y[0]..=y[1]), ink);
            }
        }
        if let Some(start) = from {
            mesh.add_colored_rect(
                Rect::from_x_y_ranges(start..=screen.right(), y[0]..=y[1]),
                ink,
            );
        }
    }
    p.add(mesh);
}

/// Where the light is on its way, a curve that bows upward.
fn way(from: Pos2, to: Pos2, t: f32) -> Pos2 {
    let lift = ((to - from).length() * 0.22).min(130.);
    let bend = from.lerp(to, 0.5) - vec2(0., lift);
    from.lerp(bend, t).lerp(bend.lerp(to, t), t)
}
/// A small light on its way to a target, with a short trail.
pub fn comet(p: &Painter, from: Pos2, to: Pos2, t: f32) {
    if !(0. ..1.).contains(&t) {
        return;
    }
    let drift = brand_phase(p.ctx(), Id::new("wordmark"));
    let head = glide(t);
    for i in (0..14).rev() {
        let back = i as f32 / 14.;
        let at = way(from, to, (head - back * 0.2).max(0.));
        let ink = brand((1. - back - drift).abs()).lerp_to_gamma(FG, 0.3 * (1. - back));
        let fade = (1. - back).powi(2);
        p.circle_filled(at, 9. * (1. - 0.6 * back), ink.gamma_multiply(0.09 * fade));
        p.circle_filled(at, 3.4 * (1. - 0.7 * back), ink.gamma_multiply(fade));
    }
}
/// A tick with a small burst of light. `t` runs from 0 to 1.
pub fn tick_mark(p: &Painter, at: Pos2, size: f32, t: f32) {
    if !(0. ..1.).contains(&t) {
        return;
    }
    let drift = brand_phase(p.ctx(), Id::new("wordmark"));
    let fade = (1. - ((t - 0.6) / 0.4).max(0.)).clamp(0., 1.);
    let out = arrive(t);
    for i in 0..10 {
        let turn = i as f32 / 10.;
        let dir = Vec2::angled(std::f32::consts::TAU * turn);
        let ink = brand((turn - drift).abs()).gamma_multiply((1. - t) * 0.9);
        let reach = size * (0.7 + 0.9 * out);
        p.line_segment(
            [at + dir * (reach - size * 0.22), at + dir * reach],
            Stroke::new(1.8_f32, ink),
        );
    }
    let grown = pop(t * 2.2);
    p.circle_filled(at, size * 0.62 * grown, MINT.gamma_multiply(fade));
    let half = size * 0.3 * grown;
    let mark = [
        at + vec2(-half, 0.05 * half),
        at + vec2(-0.25 * half, 0.7 * half),
        at + vec2(half, -0.65 * half),
    ];
    p.add(Shape::line(
        mark.to_vec(),
        Stroke::new(size * 0.12, BASE.gamma_multiply(fade)),
    ));
}
/// Grows a little past its size, then rests, as the logo's letters do.
fn pop(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let back = t - 1.;
    1. + 2.2 * back.powi(3) + 1.2 * back.powi(2)
}

#[test]
fn an_outline_closes_and_faces_outward() {
    let r = Rect::from_min_size(pos2(10., 20.), vec2(200., 40.));
    let path = around(r, 8.);
    let (first, last) = (path[0], path[path.len() - 1]);
    assert!((first.0 - last.0).length() < 1e-3);
    assert_eq!((first.2, last.2), (0., 1.));
    for (at, out, _) in &path {
        assert!(r.expand(0.01).contains(*at) && !r.shrink(9.).contains(*at));
        assert!((out.length() - 1.).abs() < 1e-4);
        assert!((*at - r.center()).dot(*out) > 0.);
    }
    assert!(path.windows(2).all(|p| (p[1].0 - p[0].0).length() < 25.));
    // Motion starts and ends where it should.
    for f in [arrive, glide, pop] {
        assert!(f(0.).abs() < 1e-5 && (f(1.) - 1.).abs() < 1e-5);
    }
    assert_eq!(way(pos2(0., 0.), pos2(9., 9.), 1.), pos2(9., 9.));
}
#[test]
fn the_dimmed_window_leaves_every_target_clear() {
    let ctx = Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(400., 300.));
    let holes = [
        Rect::from_min_size(pos2(50., 50.), vec2(60., 40.)),
        Rect::from_min_size(pos2(200., 60.), vec2(90., 90.)),
    ];
    let out = ctx.run(Default::default(), |ctx| {
        dim_around(
            &ctx.layer_painter(LayerId::background()),
            screen,
            &holes,
            0.4,
        );
    });
    let mut area = 0.;
    for s in &out.shapes {
        if let Shape::Mesh(m) = &s.shape {
            for quad in m.vertices.as_chunks::<4>().0 {
                let r = Rect::from_points(&quad.map(|v| v.pos));
                area += r.area();
                assert!(
                    holes
                        .iter()
                        .all(|h| h.intersect(r).area() < 1. || !h.shrink(1.).intersects(r))
                );
            }
        }
    }
    let open: f32 = holes.iter().map(|h| h.area()).sum();
    assert!((area - (screen.area() - open)).abs() < 1.);
}
