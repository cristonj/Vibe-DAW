//! Fonts, colors and controls shared by the studio and its editors.

mod action;
mod value_menu;
pub(crate) use value_menu::*;
mod hardware;
mod legal;
mod theme;
mod widgets;
pub use action::*;
use eframe::egui::*;
pub use hardware::*;
pub use legal::*;
pub use theme::*;
pub use widgets::*;

pub fn install_fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let mut bold = f.families[&FontFamily::Proportional].clone();
    #[cfg(windows)]
    {
        let fonts = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "C:/Windows".into())
            .join("Fonts");
        for (name, file, family) in [
            ("interface", "segoeui.ttf", FontFamily::Proportional),
            (
                "semibold",
                "seguisb.ttf",
                FontFamily::Name("semibold".into()),
            ),
            ("digits", "consola.ttf", FontFamily::Monospace),
        ] {
            if let Ok(data) = std::fs::read(fonts.join(file)) {
                f.font_data
                    .insert(name.into(), FontData::from_owned(data).into());
                if name == "semibold" {
                    bold.insert(0, name.into());
                } else {
                    f.families.get_mut(&family).unwrap().insert(0, name.into());
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        // The two static faces keep every label's weight and dimensions independent
        // of which fonts the desktop has installed. Keep egui's glyph fallbacks.
        f.font_data.insert(
            "inter".into(),
            FontData::from_static(include_bytes!("skin/inter/Inter-Regular.ttf")).into(),
        );
        f.font_data.insert(
            "inter-bold".into(),
            FontData::from_static(include_bytes!("skin/inter/Inter-SemiBold.ttf")).into(),
        );
        f.families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "inter".into());
        bold.insert(0, "inter-bold".into());
    }
    f.families.insert(FontFamily::Name("semibold".into()), bold);
    ctx.set_fonts(f);
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn title(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).font(bold(size))
}
pub fn ink(t: f32) -> Color32 {
    if t < 0.5 {
        VIOLET.lerp_to_gamma(PINK, t * 2.)
    } else {
        PINK.lerp_to_gamma(AMBER, t * 2. - 1.)
    }
}
pub fn gradient(p: &Painter, r: Rect) {
    let mut m = Mesh::default();
    for i in 0..=8 {
        let t = i as f32 / 8.;
        let x = r.left() + r.width() * t;
        m.colored_vertex(pos2(x, r.top()), ink(t));
        m.colored_vertex(pos2(x, r.bottom()), ink(t));
        let j = i * 2;
        if i > 0 {
            m.add_triangle(j - 2, j - 1, j);
            m.add_triangle(j, j - 1, j + 1)
        }
    }
    p.add(m);
}
mod wordmark;
pub use wordmark::Wordmark;
mod icons;
pub use icons::{Icon, icon};

/// Egui aligns the line box, which varies between font families. Center the visible
/// glyphs for standalone labels. Keep the normal font baseline for flowing text.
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

pub fn control(
    ui: &mut Ui,
    i: Icon,
    name: &str,
    hint: &str,
    fill: Color32,
    col: Color32,
) -> Response {
    let color = if ui.is_enabled() { col } else { DIM };
    let label =
        (!name.is_empty()).then(|| ui.painter().layout_no_wrap(name.into(), bold(13.), color));
    let width = label.as_ref().map_or(30., |g| g.size().x + 42.);
    let (r, hit) = ui.allocate_exact_size(vec2(width, 30.), Sense::click());
    let p = ui.painter();
    let face = if fill != Color32::TRANSPARENT {
        key_face(p, r, &hit, fill, false)
    } else {
        quiet_face(p, r, &hit, false)
    };
    if let Some(g) = label {
        // Center the icon and visible label together, including the gap.
        let left = face.center() - vec2((g.mesh_bounds.width() + 22.) * 0.5, 0.);
        icon(p, left + vec2(8., 0.), i, color);
        let origin = ink_origin(&g, left + vec2(22., 0.), Align::Min);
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
    if hit.is_pointer_button_down_on() || hit.hovered() || selected || hit.has_focus() {
        let fill = if hit.is_pointer_button_down_on() {
            BASE
        } else if selected {
            PANEL.lerp_to_gamma(FG, 0.09)
        } else {
            RAISED
        };
        p.rect_filled(r, 5., fill);
        if hit.has_focus() {
            p.rect_stroke(r, 5., Stroke::new(1.0_f32, ACCENT), StrokeKind::Inside);
        }
    }
    r
}
pub fn tool(ui: &mut Ui, i: Icon, hint: &str) -> Response {
    control(ui, i, "", hint, Color32::TRANSPARENT, DIM)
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
                    Color32::from_rgb(78, 33, 51)
                } else if f > 0.8 {
                    Color32::from_rgb(75, 57, 25)
                } else {
                    Color32::from_rgb(26, 58, 58)
                }
            } else {
                col
            },
        );
    }
}
