//! The original layered mark. The four letter outlines and dot are independent
//! regions of one texture at the current display scale, so the logo costs one draw call.
use eframe::egui::*;

const SIZE: Vec2 = vec2(68., 27.);
const LETTERS: [(f32, f32); 4] = [(0., 87.), (87., 114.), (114., 193.), (193., 269.)];
// Once the face and dot have arrived, sweep the same spring as a real pointer.
const SWEEP: f32 = 0.64;
const STAGGER: f32 = 0.105;
const HOVER: f32 = 0.64;
const INTRO_END: f32 = SWEEP + 3. * STAGGER + HOVER;
fn phase(age: f32, hover_age: f32, i: usize) -> f32 {
    if hover_age.is_finite() {
        return hover_age / HOVER;
    }
    let elapsed = age - SWEEP - i as f32 * STAGGER;
    if elapsed < 0. { 1. } else { elapsed / HOVER }
}
const BOP: &[(f32, f32, f32, f32)] = &[
    (0., 0., 1., 1.),
    (0.32, -0.1, 0.97, 1.04),
    (0.56, 0.015, 1.04, 0.96),
    (0.74, -0.025, 0.995, 1.01),
    (0.88, 0.004, 1., 1.),
    (1., 0., 1., 1.),
];
const DROP: &[(f32, f32, f32, f32)] = &[
    (0., -2.60, 1., 1.),
    (0.38, 0., 1.14, 0.84),
    (0.52, -0.62, 0.96, 1.05),
    (0.66, 0., 1.07, 0.93),
    (0.78, -0.18, 1., 1.),
    (0.88, 0., 1.02, 0.98),
    (1., 0., 1., 1.),
];

#[cfg(windows)]
pub(super) fn motion_allowed() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled = 0i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the supplied pointer.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
            && enabled != 0
    }
}
#[cfg(not(windows))]
pub(super) fn motion_allowed() -> bool {
    true
}

pub struct Wordmark {
    atlas: TextureHandle,
    halo: TextureHandle,
    atlas_size: Vec2,
    motion: bool,
    born: Option<f64>,
    hovered: Option<usize>,
    springs: [f64; 4],
}

// Each pose pivots at the foot of the letter.
fn pose(t: f32, keys: &[(f32, f32, f32, f32)]) -> (f32, Vec2) {
    for pair in keys.windows(2) {
        let [(a, y, xs, ys), (b, z, xe, ye)] = [pair[0], pair[1]];
        if t <= b {
            let u = ((t - a) / (b - a)).clamp(0., 1.);
            let s = if z > y { u * u } else { u * (2. - u) };
            return (lerp(y..=z, s), vec2(lerp(xs..=xe, s), lerp(ys..=ye, s)));
        }
    }
    (0., Vec2::splat(1.))
}
fn transform(r: Rect, displacement: f32, scale: Vec2) -> Rect {
    let anchor = r.center_bottom();
    let foot = anchor + vec2(0., displacement);
    Rect::from_min_max(
        foot + (r.min - anchor) * scale,
        foot + (r.max - anchor) * scale,
    )
}
// One understated wave per bar. Amplitude comes from the existing master
// meter. It cannot trigger a repaint or run independently of the transport.
fn downbeat(since_bar: f32, peak: f32, i: usize) -> f32 {
    let t = ((since_bar - i as f32 * 0.075) / 0.64).clamp(0., 1.);
    let accent = ((peak - 0.025) * 1.8).clamp(0., 1.);
    1.45 * accent * 16. * t * t * (1. - t) * (1. - t)
}
impl Wordmark {
    pub fn new(ctx: &Context, capturing: bool) -> Self {
        let png = image::load_from_memory(include_bytes!("wordmark.png"))
            .expect("embedded wordmark")
            .into_rgba8();
        // The final atlas row is the 4x raster. Blur its coverage once with
        // transparent padding, keeping the original sharp letter texture intact.
        let mut mask = image::GrayImage::new(368, 204);
        for y in 0..108 {
            for x in 0..272 {
                mask.put_pixel(
                    x + 48,
                    y + 48,
                    image::Luma([png.get_pixel(x, png.height() - 108 + y)[3]]),
                );
            }
        }
        let blur = image::imageops::fast_blur(&mask, 15.);
        let halo = ctx.load_texture(
            "Vibe halo",
            ColorImage::new(
                [368, 204],
                blur.as_raw()
                    .iter()
                    .map(|&a| Color32::from_white_alpha(a))
                    .collect(),
            ),
            TextureOptions::LINEAR,
        );
        let motion = !capturing && motion_allowed();
        let mut image = ColorImage::from_rgba_unmultiplied(
            [png.width() as usize, png.height() as usize],
            png.as_raw(),
        );
        // Preserve coverage and the baked bevel. Tint the mask on the GPU.
        if motion {
            for px in &mut image.pixels {
                let l = px.r().max(px.g()).max(px.b());
                *px = Color32::from_rgba_premultiplied(l, l, l, px.a());
            }
        }
        Self {
            halo,
            atlas_size: vec2(png.width() as f32, png.height() as f32),
            atlas: ctx.load_texture("Vibe", image, TextureOptions::LINEAR),
            motion,
            born: None,
            hovered: None,
            springs: [f64::NEG_INFINITY; 4],
        }
    }
    /// As tall as a top bar key, so the letters and the keys share both edges.
    pub fn header(&mut self, ui: &mut Ui, music: Option<(f32, f32)>) {
        self.paint(ui, music, 1.15);
    }
    pub fn draw(&mut self, ui: &mut Ui, music: Option<(f32, f32)>) {
        self.paint(ui, music, 1.);
    }
    pub fn loading(&mut self, ui: &mut Ui) {
        let scale = (ui.available_width() / SIZE.x * 0.6).min(3.5);
        let center = ui.available_rect_before_wrap().center();
        let r = Rect::from_center_size(center - vec2(0., 18.), SIZE * scale);
        ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            self.paint(ui, None, scale)
        });
        ui.painter().text(
            r.center_bottom() + vec2(0., 26.),
            Align2::CENTER_TOP,
            "Opening projects…",
            FontId::proportional(14.),
            super::DIM,
        );
    }
    fn paint(&mut self, ui: &mut Ui, music: Option<(f32, f32)>, magnification: f32) {
        let (r, hit) = ui.allocate_exact_size(SIZE * magnification, Sense::hover());
        let p = ui.painter();
        // Each row is rasterized directly from the SVG for one display scale.
        // Snap the resting quad to physical pixels before mapping its letters.
        let density = p.pixels_per_point();
        let q = (density * magnification * 4.).round().clamp(3., 16.) as u32;
        let row_height = |q: u32| (27 * q + 2) / 4;
        let y = (3..q).map(|j| row_height(j) + 2).sum::<u32>() as f32;
        let size = vec2((17 * q) as f32, row_height(q) as f32);
        let top = (r.min.to_vec2() * density).round() / density;
        let r = Rect::from_min_size(top.to_pos2(), (r.size() * density).round() / density);
        let uv = |x: f32, y: f32| pos2(x / 269., y / 107.);
        let drift = if self.motion {
            super::brand_phase(ui.ctx(), Id::new("wordmark"))
        } else {
            0.
        };
        super::tinted_mask(p, &self.halo, r.expand(12. * magnification), |x| {
            let t = ((x - r.left()) / r.width()).clamp(0., 1.);
            super::brand((t - drift).abs()).gamma_multiply(0.48)
        });
        let paint = |dest: Rect, src: Rect, alpha: f32| {
            let tex = Rect::from_min_max(
                ((vec2(0., y) + src.min.to_vec2() * size) / self.atlas_size).to_pos2(),
                ((vec2(0., y) + src.max.to_vec2() * size) / self.atlas_size).to_pos2(),
            );
            if !self.motion || src.bottom() <= 28. / 107. {
                p.image(
                    self.atlas.id(),
                    dest,
                    tex,
                    Color32::WHITE.gamma_multiply(alpha),
                );
                return;
            }
            let mut mesh = Mesh::with_texture(self.atlas.id());
            for i in 0..=10 {
                let t = i as f32 / 10.;
                let color = super::brand((lerp(src.x_range(), t) - drift).abs())
                    .lerp_to_gamma(Color32::WHITE, 0.1)
                    .gamma_multiply(alpha);
                for v in [0., 1.] {
                    mesh.vertices.push(epaint::Vertex {
                        pos: dest.lerp_inside(vec2(t, v)),
                        uv: tex.lerp_inside(vec2(t, v)),
                        color,
                    });
                }
                if i > 0 {
                    let n = 2 * i;
                    mesh.add_triangle(n - 2, n - 1, n);
                    mesh.add_triangle(n, n - 1, n + 1);
                }
            }
            p.add(mesh);
        };
        let full = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        if !self.motion {
            paint(r, full, 1.);
            return;
        }
        let now = ui.input(|i| i.time);
        let age = (now - *self.born.get_or_insert(now)) as f32;
        let over = hit.hover_pos().and_then(|pt| {
            let x = (pt.x - r.left()) * 269. / r.width();
            LETTERS.iter().position(|&(a, b)| x >= a && x < b)
        });
        if over != self.hovered {
            if let Some(i) = over
                && now - self.springs[i] > 0.64
            {
                self.springs[i] = now;
            }
            self.hovered = over;
        }
        let active = age < INTRO_END || self.springs.iter().any(|&t| now - t < 0.64);

        if active {
            ui.ctx().request_repaint();
        }
        let map = emath::RectTransform::from_to(full, r);
        for (i, (x0, x1)) in LETTERS.into_iter().enumerate() {
            let bounce = phase(age, (now - self.springs[i]) as f32, i);
            let (y, scale) = pose(bounce, BOP);
            let t = (age / 0.46).clamp(0., 1.);
            let arrive = (1. - t).powi(3) * (1. - 4. * t);
            let music_lift = if bounce >= 1. && age > INTRO_END {
                music.map_or(0., |(beat, peak)| downbeat(beat, peak, i))
            } else {
                0.
            };
            let lift = (0.26 * arrive + y) * r.height() - music_lift;
            let alpha = (t * 2.5).min(1.);
            let src = Rect::from_min_max(uv(x0, if i == 1 { 28. } else { 0. }), uv(x1, 107.));
            paint(transform(map.transform_rect(src), lift, scale), src, alpha);
            if i == 1 {
                let src = Rect::from_min_max(uv(x0, 0.), uv(x1, 28.));
                let dot = map.transform_rect(src);
                let t = (age - 0.105) / 0.51;
                let (drop, stretch) = pose(t, DROP);
                let hop = (-y).max(0.) * 60.;
                // Already repainting during playback. The dot follows musical
                // time, so a tempo change or loop cannot desynchronize it.
                let pulse = music.map_or(0., |(b, peak)| {
                    (1. - b.fract()).powi(4) * (peak * 12.).min(1.)
                });
                let dot = transform(
                    dot,
                    lift + (drop * 4. - hop) * magnification,
                    stretch * (1. + pulse * 0.21),
                );
                paint(dot, src, (t / 0.12).clamp(0., 1.));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intro_sweep_is_a_single_staggered_hover() {
        for i in 0..4 {
            let peak = SWEEP + STAGGER * i as f32 + HOVER * 0.32;
            let (y, _) = pose(phase(peak, f32::INFINITY, i), BOP);
            assert!((y + 0.1).abs() < 0.0001);
            assert_eq!(phase(0.3, f32::INFINITY, i), 1.);
            assert!(phase(INTRO_END + 0.01, f32::INFINITY, i) > 1.);
            assert_eq!(phase(peak, 0., i), 0.);
        }
    }
    #[test]
    fn downbeat_follows_level_and_never_competes_with_hover() {
        assert_eq!(downbeat(0.32, 0., 0), 0.);
        assert!(downbeat(0.32, 0.7, 0) > downbeat(0.32, 0.2, 0));
        assert!(downbeat(0.16, 1., 0) > downbeat(0.16, 1., 2));
        for i in 0..4 {
            assert_eq!(downbeat(1., 1., i), 0.);
            assert_eq!(downbeat(4.32, 1., i), 0., "no extra bounce in 5/4");
            for n in 0..400 {
                assert!((0.0..=1.46).contains(&downbeat(n as f32 * 0.01, 1., i)));
            }
        }
    }

    #[test]
    fn logo_settles_at_the_original_bounds() {
        for k in [BOP, DROP] {
            for &(at, y, sx, sy) in k {
                let (h, s) = pose(at, k);
                assert!((y - h).abs() < 0.0001 && (s - vec2(sx, sy)).length() < 0.0001);
            }
            assert_eq!(pose(5., k), (0., Vec2::splat(1.)));
        }
        assert!(LETTERS.windows(2).all(|p| p[0].1 == p[1].0));
    }
}
