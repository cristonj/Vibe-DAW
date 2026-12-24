//! Studio palette and egui style for both desktop color schemes.

use super::*;
use crate::model::{Project, Track};

/// Every surface is a neutral grey. Color is left to the music, its states and
/// the gradient.
const fn grey(v: u8) -> Color32 {
    Color32::from_rgb(v, v, v)
}
/// Shadows, sockets and slots.
pub(super) const BLACK: Color32 = grey(2);
/// Window background and recessed surfaces.
pub const BASE: Color32 = grey(9);
/// Panel and dialog backgrounds.
pub const PANEL: Color32 = grey(17);
/// Menus and floating windows.
/// How long menus and switches move, in seconds. Zero means nothing moves.
pub const MOTION: f32 = 0.1;
pub const FLOATING: Color32 = grey(25);
/// Text fields and other places to write.
pub const FIELD: Color32 = grey(27);
/// Raised controls and hover surfaces.
pub const RAISED: Color32 = grey(43);
/// The same controls under the pointer, then pressed.
pub const HOVERED: Color32 = grey(60);
pub const PRESSED: Color32 = grey(72);
/// Beat lines, then the seams between tracks.
pub const BEAT: Color32 = grey(29);
pub const SEAM: Color32 = grey(46);
/// Dividers, bar lines and control outlines.
pub const BORDER: Color32 = grey(62);
/// Primary text and icons.
pub const FG: Color32 = grey(248);
/// Secondary labels and inactive controls.
pub const DIM: Color32 = grey(196);
/// The gradient of the wordmark, Play and Record. Nothing else follows it.
pub(super) const GRADIENT: [Color32; 3] = [
    Color32::from_rgb(165, 103, 255),
    Color32::from_rgb(255, 61, 147),
    Color32::from_rgb(255, 161, 25),
];
/// Track color only.
pub const VIOLET: Color32 = Color32::from_rgb(164, 88, 255);
/// Neutral interface accent for selection and emphasis.
pub const ACCENT: Color32 = grey(236);
/// The playhead in every view. A score on white paper uses its ink instead.
pub const PLAYHEAD: Color32 = FG;
/// Playback and positive feedback.
pub const MINT: Color32 = Color32::from_rgb(0, 240, 156);
/// Warnings and meter peaks.
pub const AMBER: Color32 = Color32::from_rgb(255, 176, 0);
/// Recording and destructive actions.
pub const PINK: Color32 = Color32::from_rgb(255, 48, 128);

pub fn tint(value: Option<[u8; 3]>, fallback: Color32) -> Color32 {
    value.map_or(fallback, |[r, g, b]| Color32::from_rgb(r, g, b))
}

/// The WCAG contrast between two opaque colors, from 1 to 21.
pub(crate) fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let c = Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// Black or white, whichever reads better on this fill. Always at least 4.5:1.
pub fn readable_on(fill: Color32) -> Color32 {
    if contrast(fill, Color32::BLACK) >= contrast(fill, Color32::WHITE) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// The nearest shade of a color that reads as small text on `fill`, 4.5:1.
/// Colors that already do stay exact.
pub(crate) fn text_on(c: Color32, fill: Color32) -> Color32 {
    (0..=20)
        .map(|i| c.lerp_to_gamma(FG, i as f32 * 0.05))
        .find(|&ink| contrast(ink, fill) >= 4.5)
        .unwrap_or(FG)
}

/// A track's color as ink on the dark panels and raised keys.
pub fn track_ink(c: Color32) -> Color32 {
    text_on(c, RAISED)
}

const TRACK_COLORS: [Color32; 6] = [
    VIOLET,
    MINT,
    AMBER,
    Color32::from_rgb(20, 176, 255),
    PINK,
    Color32::from_rgb(190, 255, 30),
];

/// Cycle through track colors in project order.
pub fn color(i: usize) -> Color32 {
    TRACK_COLORS[i % TRACK_COLORS.len()]
}

/// The color a track shows in this place in the song.
pub fn track_color(t: &Track, i: usize) -> Color32 {
    tint(t.tint, color(i))
}

/// Once tracks are added, removed or moved, save the colors that came from
/// their old places so none changes. New tracks avoid their neighbors' colors.
pub fn settle_colors(before: &Project, after: &mut Project) {
    let ids = |p: &Project| p.tracks.iter().map(|t| t.id.0).collect::<Vec<_>>();
    let old = ids(before);
    if old == ids(after) {
        return;
    }
    let rgb = |c: Color32| [c.r(), c.g(), c.b()];
    for t in after.tracks.iter_mut().filter(|t| t.tint.is_none()) {
        t.tint = old
            .iter()
            .position(|&id| id == t.id.0)
            .map(|i| rgb(color(i)));
    }
    for i in 0..after.tracks.len() {
        if after.tracks[i].tint.is_some() {
            continue;
        }
        // The palette color whose nearest use is farthest away, in palette order.
        let distance = |c: [u8; 3]| {
            let near = after.tracks.iter().enumerate();
            near.filter(|(_, t)| t.tint == Some(c))
                .map(|(j, _)| j.abs_diff(i))
                .min()
                .unwrap_or(usize::MAX)
        };
        let farthest = TRACK_COLORS.map(rgb).into_iter().rev();
        let pick = farthest.max_by_key(|&c| distance(c));
        after.tracks[i].tint = pick;
    }
}

pub(crate) fn theme(ctx: &Context) {
    // The native theme arrives on the first input pass, after initialization.
    // Keep widget styles in the same palette as the painted instrument panels.
    ctx.set_theme(Theme::Dark);
    install_fonts(ctx);
    let mut v = Visuals::dark();
    v.disabled_alpha = 0.46;
    v.panel_fill = PANEL;
    // Native egui menus, submenus and context popovers all use window_fill.
    v.window_fill = FLOATING;
    v.window_stroke = Stroke::new(1.0_f32, Color32::from_white_alpha(38));
    // Let the translucent window continue under the native title bar.
    v.window_highlight_topmost = false;
    v.menu_corner_radius = CornerRadius::same(11);
    v.extreme_bg_color = BASE;
    v.faint_bg_color = BASE;
    v.override_text_color = Some(FG);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_white_alpha(34));
    v.widgets.noninteractive.fg_stroke.color = FG;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.open.weak_bg_fill = RAISED;
    v.widgets.inactive.fg_stroke.color = FG;
    v.widgets.hovered.weak_bg_fill = HOVERED;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, grey(104));
    v.widgets.active.weak_bg_fill = PRESSED;
    v.selection.bg_fill = grey(82);
    v.selection.stroke.color = FG;
    v.hyperlink_color = ACCENT;
    v.slider_trailing_fill = true;
    for style in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
        &mut v.widgets.noninteractive,
    ] {
        style.corner_radius = CornerRadius::same(5);
        style.expansion = 0.;
    }
    v.window_corner_radius = CornerRadius::same(10);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(5., 6.);
        s.spacing.button_padding = vec2(9., 5.);
        s.spacing.interact_size.y = 27.;
        s.spacing.slider_width = 106.;
        s.animation_time = if wordmark::motion_allowed() {
            MOTION
        } else {
            0.
        };
        s.drag_value_text_style = TextStyle::Button;
        s.number_formatter = style::NumberFormatter::new(|value, decimals| {
            crate::units::minus(emath::format_with_decimals_in_range(value, decimals))
        });
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles.insert(TextStyle::Button, bold(13.));
    })
}
#[test]
fn studio_palette_survives_a_light_desktop_and_theme_changes() {
    let ctx = Context::default();
    theme(&ctx);
    for appearance in [Theme::Light, Theme::Dark, Theme::Light] {
        let _ = ctx.run(
            RawInput {
                system_theme: Some(appearance),
                ..Default::default()
            },
            |ctx| {
                let style = ctx.style();
                assert_eq!(style.visuals.extreme_bg_color, BASE);
                assert_eq!(style.visuals.widgets.inactive.weak_bg_fill, RAISED);
                assert_eq!(style.visuals.override_text_color, Some(FG));
                assert_eq!(style.text_styles[&TextStyle::Button], bold(13.));
            },
        );
    }
}

#[test]
fn text_and_control_colors_meet_their_contrast() {
    for fill in [BASE, PANEL, RAISED] {
        for ink in [FG, DIM, ACCENT, MINT, AMBER] {
            assert!(contrast(ink, fill) >= 4.5, "{ink:?} on {fill:?}");
        }
        for i in 0..6 {
            assert!(
                contrast(track_ink(color(i)), fill) >= 4.5,
                "{i} on {fill:?}"
            );
        }
    }
    for fill in [PANEL, FLOATING] {
        assert!(contrast(BOX_EDGE, fill) >= 3.);
    }
    assert!(contrast(BASE, ACCENT) >= 4.5);
    // Any color a musician can pick for a clip or a track.
    for i in 0..4096u32 {
        let part = |shift: u32| ((i >> shift & 15) * 17) as u8;
        let fill = Color32::from_rgb(part(8), part(4), part(0));
        assert!(contrast(readable_on(fill), fill) >= 4.5, "{fill:?}");
        assert!(contrast(track_ink(fill), RAISED) >= 4.5, "{fill:?}");
    }
}
