//! Vibe's original duotone icons. `cristonj/shared-icons` holds the vectors.
//! scripts/native-icons.mjs draws it once per physical size. A glyph is one quad
//! sampled 1:1, with solid and soft tones held in a single coverage sheet.
use crate::model::Sound;
use eframe::egui::*;
use std::sync::Arc;

mod glyphs;
use glyphs::{GRID, Glyph, SHEETS};

/// Box in points around the original 24-unit grid.
const SIZE: f32 = 18.;

#[derive(Clone, Copy)]
pub enum Icon {
    Undo,
    Redo,
    Save,
    Stop,
    Play,
    Pause,
    Loop,
    Start,
    Next,
    Import,
    Update,
    Producer,
    ThreadColumn,
    Tracks,
    Collapse,
    Expand,
    Settings,
    Close,
    Plus,
    More,
    Pin,
    ZoomIn,
    ZoomOut,
    Copy,
    Music,
    Attach,
    Sliders,
    Pen,
    Bookmark,
    Archive,
    Send,
    Check,
    History,
    Threads,
    Folder,
    Trash,
    Brain,
    NewChat,
    Instrument(Sound),
}
impl Icon {
    fn paint_or_glyph(self, p: &Painter, at: Pos2, c: Color32) -> Option<Glyph> {
        Some(match self {
            Self::Undo => Glyph::Undo2,
            Self::Redo => Glyph::Redo2,
            Self::Stop => Glyph::Square,
            Self::Play => Glyph::Play,
            Self::Pause => Glyph::Pause,
            Self::Loop => Glyph::Repeat,
            Self::Start | Self::Next => Glyph::SkipBack,
            Self::Update => {
                let stroke = Stroke::new(1.65_f32, c);
                p.circle_stroke(at, 7.45, stroke);
                p.line_segment([at + vec2(0., 4.), at - vec2(0., 3.)], stroke);
                p.add(Shape::line(
                    vec![at + vec2(-3.5, 0.), at - vec2(0., 3.5), at + vec2(3.5, 0.)],
                    stroke,
                ));
                return None;
            }
            Self::Import => Glyph::Download,
            Self::Producer => {
                // A conversation bubble for the panel, distinct from the new-chat plus.
                let mid = at - vec2(0., 1.);
                p.add(Shape::convex_polygon(
                    vec![mid + vec2(-5., 4.), mid + vec2(1., 4.), mid + vec2(-5., 9.)],
                    c,
                    Stroke::NONE,
                ));
                p.rect_filled(Rect::from_center_size(mid, vec2(16., 12.)), 4., c);
                for dx in [-4., 0., 4.] {
                    p.circle_filled(mid + vec2(dx, 0.), 1.15, super::PANEL);
                }
                return None;
            }
            Self::ThreadColumn => Glyph::Layers,
            Self::Tracks => Glyph::PanelLeft,
            Self::Collapse => Glyph::ChevronDown,
            Self::Expand => Glyph::ChevronUp,
            Self::Settings => Glyph::Settings,
            Self::Close => Glyph::X,
            Self::Plus => {
                let stroke = Stroke::new(2.2_f32, c);
                for arm in [vec2(6., 0.), vec2(0., 6.)] {
                    p.line_segment([at - arm, at + arm], stroke);
                }
                return None;
            }
            Self::Pin => {
                let stroke = Stroke::new(1.7_f32, c);
                let pts = [
                    (-4., -6.),
                    (4., -6.),
                    (2.7, -5.),
                    (2.7, -1.),
                    (5., 2.),
                    (-5., 2.),
                    (-2.7, -1.),
                    (-2.7, -5.),
                ]
                .map(|(x, y)| at + vec2(x, y));
                p.add(Shape::closed_line(pts.to_vec(), stroke));
                p.line_segment([at + vec2(0., 2.), at + vec2(0., 7.)], stroke);
                return None;
            }
            Self::More => {
                for x in [-5., 0., 5.] {
                    p.circle_filled(at + vec2(x, 0.), 1.55, c);
                }
                return None;
            }
            Self::ZoomIn => Glyph::ZoomIn,
            Self::ZoomOut => Glyph::ZoomOut,
            Self::Copy => Glyph::Copy,
            Self::Sliders => Glyph::SlidersHorizontal,
            Self::Bookmark => Glyph::Bookmark,
            Self::Archive => Glyph::Archive,
            Self::Pen => Glyph::Pencil,
            Self::Send => Glyph::ArrowUp,
            Self::Check => Glyph::Check,
            Self::History => Glyph::History,
            Self::Threads => Glyph::Library,
            Self::Folder => Glyph::FolderOpen,
            Self::Trash => Glyph::Trash,
            Self::Brain => Glyph::Brain,
            Self::NewChat => Glyph::MessageSquarePlus,
            Self::Music | Self::Instrument(Sound::Pluck) => Glyph::Music,
            Self::Instrument(Sound::Audio | Sound::Lead) => Glyph::AudioLines,
            Self::Instrument(Sound::Keys) => Glyph::Piano,
            Self::Instrument(Sound::Drums) => Glyph::Drum,
            Self::Save => Glyph::Save,
            Self::Attach => Glyph::Paperclip,
            Self::Instrument(Sound::Bass) => Glyph::Bass,
            Self::Instrument(Sound::Pad) => Glyph::Pad,
            Self::Instrument(Sound::Bell) => Glyph::Bell,
        })
    }
}

struct Sheet {
    px: usize,
    texture: TextureHandle,
}
/// Decoded on first use at a display scale, then kept by that egui context.
fn sheet(ctx: &Context, density: f32) -> Arc<Sheet> {
    let want = SIZE * density;
    let miss = |px: usize| (px as f32 - want).abs();
    let (px, png) = SHEETS
        .into_iter()
        .min_by(|a, b| miss(a.0).total_cmp(&miss(b.0)))
        .expect("icon sheets");
    let id = Id::new(("icons", px));
    if let Some(sheet) = ctx.data(|d| d.get_temp::<Arc<Sheet>>(id)) {
        return sheet;
    }
    let coverage = image::load_from_memory(png)
        .expect("embedded icons")
        .into_luma8();
    let size = [coverage.width() as usize, coverage.height() as usize];
    let pixels = coverage
        .as_raw()
        .iter()
        .map(|&a| Color32::from_white_alpha(a))
        .collect();
    let sheet = Arc::new(Sheet {
        px,
        // Whole pixels at whole positions need no filtering or guard gutters.
        texture: ctx.load_texture(
            format!("Icons {px}"),
            ColorImage::new(size, pixels),
            TextureOptions::NEAREST,
        ),
    });
    ctx.data_mut(|d| d.insert_temp(id, sheet.clone()));
    sheet
}
/// Destination on whole physical pixels, at exactly the size of one sheet cell.
fn place(at: Pos2, px: usize, density: f32) -> Rect {
    let px = px as f32;
    let corner = (at.to_vec2() * density - Vec2::splat(px / 2.)).round();
    Rect::from_min_size((corner / density).to_pos2(), Vec2::splat(px / density))
}

pub fn icon(p: &Painter, at: Pos2, i: Icon, c: Color32) {
    let Some(glyph) = i.paint_or_glyph(p, at, c) else {
        return;
    };
    let density = p.pixels_per_point();
    let sheet = sheet(p.ctx(), density);
    let cell = vec2(1. / GRID[0] as f32, 1. / GRID[1] as f32);
    let n = glyph as usize;
    let corner = vec2((n % GRID[0]) as f32, (n / GRID[0]) as f32) * cell;
    let mut uv = Rect::from_min_size(corner.to_pos2(), cell);
    if matches!(i, Icon::Next) {
        std::mem::swap(&mut uv.min.x, &mut uv.max.x);
    }
    p.image(sheet.texture.id(), place(at, sheet.px, density), uv, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_match_the_grid_and_every_glyph_has_ink() {
        for (px, png) in SHEETS {
            let sheet = image::load_from_memory(png).unwrap().into_luma8();
            let [columns, rows] = GRID;
            assert_eq!(
                (sheet.width() as usize, sheet.height() as usize),
                (columns * px, rows * px)
            );
            for n in 0..glyphs::GLYPH_COUNT {
                let (left, top) = (n % columns * px, n / columns * px);
                let ink = (0..px * px).any(|i| {
                    let (x, y) = (left + i % px, top + i / px);
                    sheet.get_pixel(x as u32, y as u32).0[0] > 200
                });
                assert!(ink, "glyph {n} is blank at {px}px");
            }
        }
    }
    #[test]
    fn glyphs_land_on_physical_pixels_near_their_anchor() {
        for density in [1., 1.1, 1.25, 1.5, 1.75, 2., 2.25, 3.] {
            let px = (SIZE * density).round() as usize;
            for step in 0..40 {
                let at = pos2(100. + step as f32 * 0.17, 30. + step as f32 * 0.31);
                let r = place(at, px, density);
                let corner = r.min.to_vec2() * density;
                assert!((corner - corner.round()).length() < 0.001);
                assert!((r.width() * density - px as f32).abs() < 0.001);
                let drift = (r.center() - at) * density;
                assert!(drift.x.abs() <= 0.501 && drift.y.abs() <= 0.501);
            }
        }
    }
}
