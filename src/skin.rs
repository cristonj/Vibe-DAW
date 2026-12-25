//! Fonts, colors and controls shared by the studio and its editors.

mod action;
mod value_menu;
pub(crate) use value_menu::*;
mod hardware;
mod legal;
mod light;
mod names;
mod theme;
mod widgets;
pub use action::*;
use eframe::egui::*;
pub use hardware::*;
pub use legal::*;
pub use light::*;
pub use names::*;
pub use theme::*;
pub use widgets::*;

pub fn install_fonts(ctx: &Context) {
    ctx.set_fonts(fonts());
}
/// Every face Vibe writes with, on screen and in a PDF.
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    // Medium for words and Bold for names, so small labels stay strong on black.
    // The same faces on every system keep each label's width independent of the
    // fonts installed there. Egui's own fonts still cover symbols.
    let plain = f.families[&FontFamily::Proportional].clone();
    let mut faces = |name: &str, data: FontData| {
        f.font_data.insert(name.into(), data.into());
        name.to_owned()
    };
    let medium = faces(
        "inter-medium",
        FontData::from_static(include_bytes!("skin/inter/Inter-Medium.ttf")),
    );
    let heavy = faces(
        "inter-bold",
        FontData::from_static(include_bytes!("skin/inter/Inter-Bold.ttf")),
    );
    // The same letters with digits of one width, for numbers that keep changing.
    let digits = faces(
        "inter-digits",
        FontData::from_static(include_bytes!("skin/inter/Digits-Medium.ttf")),
    );
    let bold_digits = faces(
        "inter-bold-digits",
        FontData::from_static(include_bytes!("skin/inter/Digits-Bold.ttf")),
    );
    let mut fallback = plain;
    // Has the lines and boxes that the others lack.
    fallback.push("Hack".into());
    #[cfg(windows)]
    {
        // Scripts Inter has no letters for, and digits of one width.
        let fonts = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "C:/Windows".into())
            .join("Fonts");
        let system = |file| std::fs::read(fonts.join(file)).map(FontData::from_owned);
        if let Ok(data) = system("seguisb.ttf") {
            fallback.insert(0, faces("system", data));
        }
        if let Ok(data) = system("consolab.ttf") {
            let digits = faces("digits", data);
            f.families
                .get_mut(&FontFamily::Monospace)
                .unwrap()
                .insert(0, digits);
        }
    }
    #[cfg(not(windows))]
    {
        let known = [
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/DejaVuSans.ttf",
            "/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf",
        ];
        if let Some(data) = known.iter().find_map(|path| std::fs::read(path).ok()) {
            fallback.insert(0, faces("system", FontData::from_owned(data)));
        }
    }
    let family = |first| {
        std::iter::once(first)
            .chain(fallback.clone())
            .collect::<Vec<_>>()
    };
    for (name, digits, words) in [
        ("digits", digits, &medium),
        ("bold digits", bold_digits, &heavy),
    ] {
        let mut list = family(words.clone());
        list.insert(0, digits);
        f.families.insert(FontFamily::Name(name.into()), list);
    }
    f.families.insert(FontFamily::Proportional, family(medium));
    f.families
        .insert(FontFamily::Name("bold".into()), family(heavy));
    f.font_data.insert(
        "notation".into(),
        FontData::from_static(include_bytes!("studio/score/notation.ttf")).into(),
    );
    f.families
        .insert(FontFamily::Name("notation".into()), vec!["notation".into()]);
    f
}
#[test]
fn letters_of_other_languages_and_lines_have_a_shape() {
    let ctx = Context::default();
    install_fonts(&ctx);
    let _ = ctx.run(RawInput::default(), |_| {});
    for font in [FontId::proportional(14.), bold(14.)] {
        for text in ["─", "Привет", "Ελλάδα", "Zażółć", "Việt"] {
            assert!(ctx.fonts(|f| f.has_glyphs(&font, text)), "{text}");
        }
    }
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
/// For a number that changes while you watch it.
pub fn digits(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("digits".into()))
}
pub fn bold_digits(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold digits".into()))
}
#[test]
fn counting_digits_share_one_width() {
    let ctx = Context::default();
    install_fonts(&ctx);
    let _ = ctx.run(RawInput::default(), |ctx| {
        for font in [digits(12.), bold_digits(17.5)] {
            let width = |c| ctx.fonts(|f| f.glyph_width(&font, c));
            for c in "0123456789−+".chars() {
                assert_eq!(width(c), width('0'), "{c}");
            }
        }
    });
}
pub fn title(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).font(bold(size))
}
mod wordmark;
pub use wordmark::Wordmark;
pub(crate) use wordmark::motion_allowed;
mod icons;
pub use icons::{Icon, heading_icon, icon};

/// Egui aligns the line box, which varies between font families. Center the
/// capitals of standalone labels. Keep the normal font baseline for flowing text.
pub fn centered_text(p: &Painter, center: Pos2, label: &str, font: FontId, color: Color32) {
    anchored_text(p, center, Align::Center, label, font, color);
}

pub fn anchored_text(
    p: &Painter,
    at: Pos2,
    align: Align,
    label: &str,
    font: FontId,
    color: Color32,
) {
    let g = p.layout_no_wrap(label.into(), font, color);
    if g.mesh_bounds.is_positive() {
        p.galley(ink_origin(&g, at, align), g, color);
    }
}

/// Stable during drag, scroll and resize. One random seed per app launch.
pub fn brand_phase(ctx: &Context, id: Id) -> f32 {
    use std::{
        hash::{BuildHasher, RandomState},
        sync::LazyLock,
    };
    static SEED: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    let hash = SEED.hash_one(id);
    let start = (hash as u32 as f64 / u32::MAX as f64) * std::f64::consts::TAU;
    // Separate phase and speed so nearby highlights do not stay locked together.
    let period = 19. + 10. * ((hash >> 32) as f64 / u32::MAX as f64);
    if ctx.style().animation_time == 0. {
        return 0.;
    }
    let (time, visible) = ctx.input(|i| {
        (
            i.time,
            i.focused && !i.viewport().minimized.unwrap_or(false),
        )
    });
    if visible {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    0.5 - 0.5 * (start + time * std::f64::consts::TAU / period).cos() as f32
}

pub fn brand(t: f32) -> Color32 {
    let [start, middle, end] = GRADIENT;
    let t = t.clamp(0., 1.);
    if t < 0.5 {
        start.lerp_to_gamma(middle, t * 2.)
    } else {
        middle.lerp_to_gamma(end, t * 2. - 1.)
    }
}

/// Move the label and gradient together; the exposed wall stays in its socket.
pub fn brand_key(p: &Painter, hit: &Response, rect: Rect, radius: f32) -> Rect {
    let down = hit.is_pointer_button_down_on();
    let face = rect
        .shrink2(vec2(0., 1.))
        .translate(vec2(0., if down { 1.5 } else { 0. }));
    let base = face.translate(vec2(0., if down { 0.5 } else { 2. }));
    let shadow = Shadow {
        offset: [0, 2],
        blur: 5,
        spread: 0,
        color: Color32::from_black_alpha(98),
    };
    p.add(shadow.as_shape(base, CornerRadius::same((radius + 2.) as u8)));
    gradient_surface(
        p,
        hit.id,
        face,
        radius,
        false,
        base.top() - face.top(),
        if down {
            0.04
        } else if hit.hovered() {
            0.25
        } else {
            0.14
        },
    );
    face
}

/// Vertical slices keep the gradient continuous through rounded corners.
pub fn brand_face(p: &Painter, id: Id, rect: Rect, radius: f32, cap: bool, light: f32) {
    gradient_surface(p, id, rect, radius, cap, 0., light)
}
fn gradient_surface(
    p: &Painter,
    id: Id,
    rect: Rect,
    radius: f32,
    cap: bool,
    depth: f32,
    light: f32,
) {
    if !rect.is_positive() || !p.clip_rect().intersects(rect) {
        return;
    }
    let drift = brand_phase(p.ctx(), id);
    let pixel = 1. / p.pixels_per_point();
    let rect = if cap { rect } else { rect.shrink(0.5 * pixel) };
    if !rect.is_positive() {
        return;
    }
    let radius = if cap {
        radius
    } else {
        (radius + 2.).min(rect.height() * 0.32)
    };
    let radius = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let mut mesh = Mesh::default();
    for i in 0..=17 {
        let d = i.min(17 - i) as f32;
        let angle = d.min(6.) * std::f32::consts::FRAC_PI_2 / 6.;
        let inset = radius * (1. - angle.sin());
        let dx = if d <= 6. {
            radius * (1. - angle.cos())
        } else {
            radius + (rect.width() - 2. * radius) * (d - 6.) / 5.
        };
        let x = if i <= 8 {
            rect.left() + dx
        } else {
            rect.right() - dx
        };
        let color =
            brand(((x - rect.left()) / rect.width() - drift).abs()).lerp_to_gamma(FG, light);
        let top = rect.top() + inset;
        let bottom = rect.bottom() - if cap { 0. } else { inset };
        let bevel = if cap {
            0.
        } else {
            ((bottom - top) * 0.25).min(1.8)
        };
        for (y, ink) in [
            (top, color.lerp_to_gamma(Color32::WHITE, 0.24)),
            (lerp(top..=bottom, 0.45), color),
            (bottom - bevel, color.lerp_to_gamma(BASE, 0.09)),
            (bottom, color.lerp_to_gamma(BASE, 0.38)),
        ] {
            mesh.colored_vertex(pos2(x, y), ink);
        }
        if i > 0 {
            for n in i * 4..i * 4 + 3 {
                mesh.add_triangle(n - 4, n - 3, n);
                mesh.add_triangle(n, n - 3, n + 1);
            }
        }
    }
    // Project the exact face colors down the sidewall. The face, bevel,
    // sidewall and glow all sample the same phase and horizontal positions.
    if depth > 0. {
        let mut wall = Mesh::default();
        for v in mesh.vertices.iter().skip(3).step_by(4) {
            let n = wall.vertices.len() as u32;
            wall.colored_vertex(v.pos, v.color);
            wall.colored_vertex(v.pos + vec2(0., depth), v.color.lerp_to_gamma(BASE, 0.36));
            if n > 0 {
                wall.add_triangle(n - 2, n - 1, n);
                wall.add_triangle(n, n - 1, n + 1);
            }
        }
        p.add(wall);
    }
    if !cap {
        // One physical pixel of edge coverage, followed by a wider falloff.
        // Include both side walls so the rim follows the bevel at the corners.
        let inner = rect.shrink(radius);
        let mut rim = Mesh::default();
        for idx in (0..18)
            .map(|i| i * 4)
            .chain([69, 70])
            .chain((0..18).rev().map(|i| i * 4 + 3))
            .chain([2, 1, 0])
        {
            let mut v = mesh.vertices[idx];
            let normal = (v.pos - inner.clamp(v.pos)).normalized();
            if depth > 0. && idx % 4 == 3 {
                v.pos.y += depth;
                v.color = v.color.lerp_to_gamma(BASE, 0.36);
            }
            let n = rim.vertices.len() as u32;
            let shine = (-normal.y).max(0.);
            let edge = v.color.lerp_to_gamma(Color32::WHITE, shine * 0.42);
            rim.colored_vertex(v.pos, edge);
            rim.colored_vertex(v.pos + normal * pixel, v.color.gamma_multiply(0.16));
            rim.colored_vertex(v.pos + normal * 4., v.color.gamma_multiply(0.045));
            rim.colored_vertex(v.pos + normal * 10., Color32::TRANSPARENT);
            if n > 0 {
                for k in n..n + 3 {
                    rim.add_triangle(k - 4, k - 3, k);
                    rim.add_triangle(k, k - 3, k + 1);
                }
            }
        }
        p.add(rim);
    }
    p.add(mesh);
}

pub fn brand_dot(p: &Painter, id: Id, at: Pos2, r: f32) {
    let drift = brand_phase(p.ctx(), id);
    let half = 0.5 / p.pixels_per_point();
    let mut mesh = Mesh::default();
    let rings = [
        (0., 1.),
        (r * 0.5, 1.),
        (r - half, 1.),
        (r + half, 0.19),
        (r + 4., 0.065),
        (r + 11., 0.),
    ];
    let stride = rings.len() as u32;
    for i in 0..=48 {
        let dir = Vec2::angled(std::f32::consts::TAU * i as f32 / 48.);
        for (j, (radius, alpha)) in rings.into_iter().enumerate() {
            let t = 0.5 + 0.5 * dir.x * radius.min(r) / r;
            let y = dir.y * radius.min(r) / r;
            let color = brand((t - drift).abs())
                .lerp_to_gamma(FG, 0.09 + 0.28 * (-y).max(0.))
                .lerp_to_gamma(BASE, 0.22 * y.max(0.));
            mesh.colored_vertex(at + dir * radius, color.gamma_multiply(alpha));
            if i > 0 && j > 0 {
                let n = i * stride + j as u32;
                mesh.add_triangle(n - stride - 1, n - stride, n);
                mesh.add_triangle(n - stride - 1, n, n - 1);
            }
        }
    }
    p.add(mesh);
}

pub fn control(
    ui: &mut Ui,
    i: Icon,
    name: &str,
    hint: &str,
    fill: Color32,
    col: Color32,
) -> Response {
    control_key(ui, i, name, hint, fill, col, false)
}

/// The same key with an arrow, for one that opens a menu.
pub fn menu_control(
    ui: &mut Ui,
    i: Icon,
    name: &str,
    hint: &str,
    fill: Color32,
    col: Color32,
) -> Response {
    control_key(ui, i, name, hint, fill, col, true)
}

fn control_key(
    ui: &mut Ui,
    i: Icon,
    name: &str,
    hint: &str,
    fill: Color32,
    col: Color32,
    menu: bool,
) -> Response {
    // The arrow and the gap before it.
    let arrow = if menu { 14. } else { 0. };
    let color = if ui.is_enabled() { col } else { DIM };
    let label =
        (!name.is_empty()).then(|| ui.painter().layout_no_wrap(name.into(), bold(13.), color));
    let width = label.as_ref().map_or(30., |g| g.size().x + 42. + arrow);
    let (r, hit) = ui.allocate_exact_size(vec2(width, 30.), Sense::click());
    let p = ui.painter();
    let face = if fill != Color32::TRANSPARENT {
        key_face(p, r, &hit, fill, false)
    } else {
        quiet_face(p, r, &hit, false)
    };
    if let Some(g) = label {
        // Center the icon and visible label together, including the gap.
        let left = face.center() - vec2((g.mesh_bounds.width() + 22. + arrow) * 0.5, 0.);
        icon(p, left + vec2(9., 0.), i, color);
        let origin = ink_origin(&g, left + vec2(22., 0.), Align::Min);
        if menu {
            let c = left + vec2(22. + g.mesh_bounds.width() + 10., 0.);
            p.add(Shape::line(
                vec![c - vec2(4., 2.), c + vec2(0., 2.), c + vec2(4., -2.)],
                Stroke::new(1.9_f32, color),
            ));
        }
        p.galley(origin, g, color);
    } else {
        icon(p, face.center(), i, color);
    }
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            ui.is_enabled(),
            if name.is_empty() { hint } else { name },
        )
    });
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint)
}

pub fn quiet_face(p: &Painter, r: Rect, hit: &Response, selected: bool) -> Rect {
    if let Some(fill) = action::glass_highlight(hit, selected) {
        return glass_face(p, r, hit, fill);
    }
    r
}
/// How far the glyph of an icon button sits inside its hover face.
const GLYPH_INSET: f32 = 8.;
/// Buttons at the right end of a row, last one first. The glyph of an icon
/// button ends where the lists and dividers below it do. Its hover face reaches
/// into the margin, without telling the panel that it grew.
pub fn trailing<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    beyond(
        ui,
        GLYPH_INSET,
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            add(ui)
        },
    )
}
/// A scrolling list whose rows end where everything above it does. Its scrollbar
/// has the margin beside it.
pub fn list<R>(
    ui: &mut Ui,
    area: ScrollArea,
    add: impl FnOnce(&mut Ui) -> R,
) -> scroll_area::ScrollAreaOutput<R> {
    let width = ui.available_width();
    beyond(ui, 10., *ui.layout(), |ui| {
        let clip = ui.clip_rect();
        let room = clip.with_max_x(clip.right().max(ui.max_rect().right()));
        ui.set_clip_rect(room.intersect(ui.ctx().screen_rect()));
        area.show(ui, |ui| {
            ui.set_width(width);
            add(ui)
        })
    })
}
fn beyond<R>(ui: &mut Ui, by: f32, layout: Layout, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut room = ui.available_rect_before_wrap();
    let edge = room.right();
    room.max.x += by;
    let mut inner = ui.new_child(UiBuilder::new().max_rect(room).layout(layout));
    let out = add(&mut inner);
    let used = inner.min_rect();
    ui.advance_cursor_after_rect(used.with_max_x(used.right().min(edge)));
    out
}

/// A quiet button at the left end of a row. Its words start where the text above
/// it does, and its hover face reaches into the margin.
pub fn leading<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut room = ui.available_rect_before_wrap();
    let edge = room.left();
    room.min.x -= ui.spacing().button_padding.x;
    let row = Layout::left_to_right(Align::Center);
    let mut inner = ui.new_child(UiBuilder::new().max_rect(room).layout(row));
    let out = add(&mut inner);
    let used = inner.min_rect();
    ui.advance_cursor_after_rect(used.with_min_x(used.left().max(edge)));
    out
}

/// What a thread is up to. The first one is the most pressing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Stopped,
    Asks,
    Works,
    Done,
}
impl Status {
    pub fn ink(self) -> Color32 {
        match self {
            Self::Stopped => PINK,
            Self::Asks => AMBER,
            Self::Works => MINT,
            Self::Done => ACCENT,
        }
    }
    /// For screen readers and hover texts.
    pub fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Asks => "has a question",
            Self::Works => "working",
            Self::Done => "done",
        }
    }
    /// A mark about 10 points wide. Each has its own shape, so it reads without color.
    pub fn paint(self, p: &Painter, at: Pos2) {
        let ink = self.ink();
        let pen = Stroke::new(1.9_f32, ink);
        match self {
            // An unfinished ring.
            Self::Works => {
                let arc = (0..=18).map(|i| {
                    let turn = -0.25 + 0.75 * i as f32 / 18.;
                    at + Vec2::angled(turn * std::f32::consts::TAU) * 3.9
                });
                p.add(Shape::line(arc.collect(), pen));
            }
            Self::Done => {
                let tick = [vec2(-4., 0.2), vec2(-1.2, 3.), vec2(4., -3.)];
                p.add(Shape::line(tick.map(|v| at + v).to_vec(), pen));
            }
            Self::Asks => {
                centered_text(p, at, "?", bold(13.), ink);
            }
            Self::Stopped => {
                centered_text(p, at, "!", bold(13.), ink);
            }
        }
    }
}

pub fn tool(ui: &mut Ui, i: Icon, hint: &str) -> Response {
    control(ui, i, "", hint, Color32::TRANSPARENT, DIM)
}
/// One of a few tools in a row, of which one is on.
pub fn tool_choice(ui: &mut Ui, i: Icon, name: &str, hint: &str, on: bool) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(28., 28.), Sense::click());
    let face = quiet_face(ui.painter(), r, &hit, on);
    icon(ui.painter(), face.center(), i, if on { FG } else { DIM });
    hit.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), on, name));
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint)
}
pub fn level(p: &Painter, r: Rect, peak: f32, vertical: bool) {
    let n = if vertical {
        (r.height() / 4.).floor()
    } else {
        (r.width() / 5.).floor()
    }
    .max(1.);
    let on = 1. + peak.max(0.0001).log10() / 2.5;
    for i in 0..n as usize {
        let f = i as f32 / n;
        let col = if f >= on {
            BORDER
        } else if f > 0.94 {
            PINK
        } else if f > 0.8 {
            AMBER
        } else {
            MINT
        };
        let sl = if vertical {
            Rect::from_min_size(
                pos2(r.left(), r.bottom() - (i + 1) as f32 * 4.),
                vec2(r.width(), 3.),
            )
        } else {
            Rect::from_min_size(
                pos2(r.left() + i as f32 * 5., r.top()),
                vec2(4., r.height()),
            )
        };
        p.rect_filled(
            sl,
            0.,
            if f >= on {
                if f > 0.94 {
                    BASE.lerp_to_gamma(PINK, 0.24)
                } else if f > 0.8 {
                    BASE.lerp_to_gamma(AMBER, 0.22)
                } else {
                    BASE.lerp_to_gamma(MINT, 0.17)
                }
            } else {
                col
            },
        );
    }
}
