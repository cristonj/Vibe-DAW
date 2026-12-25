//! Vibe's control icons. `cristonj/shared-icons` holds the drawings and
//! scripts/native-icons.mjs draws them once per physical size. A glyph is one quad
//! sampled 1:1, with line and tint held in a single coverage sheet.
use crate::model::Sound;
use eframe::egui::*;
use std::sync::Arc;

mod glyphs;
use glyphs::{GRID, Glyph, SHEETS};

/// Box in points around the 24-unit grid.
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
    Unfold,
    Branch,
    Back,
    Settings,
    Close,
    Plus,
    More,
    Pin,
    Search,
    ZoomIn,
    ZoomOut,
    Copy,
    Music,
    Attach,
    File,
    Image,
    AudioFile,
    Mention,
    Mic,
    Sliders,
    Pen,
    Pointer,
    Brush,
    Eraser,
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
    fn glyph(self) -> Glyph {
        match self {
            Self::Undo => Glyph::Undo,
            Self::Redo => Glyph::Redo,
            Self::Save => Glyph::Save,
            Self::Stop => Glyph::Stop,
            Self::Play => Glyph::Play,
            Self::Pause => Glyph::Pause,
            Self::Loop => Glyph::Repeat,
            Self::Start => Glyph::SkipBack,
            Self::Next => Glyph::SkipForward,
            Self::Import => Glyph::Download,
            Self::Update => Glyph::Update,
            Self::Producer => Glyph::Message,
            Self::ThreadColumn => Glyph::PanelRight,
            Self::Tracks => Glyph::PanelLeft,
            Self::Collapse => Glyph::ChevronDown,
            Self::Expand => Glyph::ChevronUp,
            Self::Unfold => Glyph::ChevronRight,
            Self::Branch => Glyph::Branch,
            Self::Back => Glyph::ChevronLeft,
            Self::Settings => Glyph::Settings,
            Self::Close => Glyph::X,
            Self::Plus => Glyph::Plus,
            Self::More => Glyph::Ellipsis,
            Self::Pin => Glyph::Pin,
            Self::Search => Glyph::Search,
            Self::ZoomIn => Glyph::ZoomIn,
            Self::ZoomOut => Glyph::ZoomOut,
            Self::Copy => Glyph::Copy,
            Self::Music => Glyph::Music,
            Self::Attach => Glyph::Paperclip,
            Self::File => Glyph::File,
            Self::Image => Glyph::Image,
            Self::AudioFile => Glyph::AudioFile,
            Self::Mention => Glyph::AtSign,
            Self::Mic => Glyph::Mic,
            Self::Sliders => Glyph::SlidersHorizontal,
            Self::Pen => Glyph::Pencil,
            Self::Pointer => Glyph::Pointer,
            Self::Brush => Glyph::Brush,
            Self::Eraser => Glyph::Eraser,
            Self::Bookmark => Glyph::Bookmark,
            Self::Archive => Glyph::Archive,
            Self::Send => Glyph::ArrowUp,
            Self::Check => Glyph::Check,
            Self::History => Glyph::History,
            Self::Threads => Glyph::Messages,
            Self::Folder => Glyph::Folder,
            Self::Trash => Glyph::Trash,
            Self::Brain => Glyph::Brain,
            Self::NewChat => Glyph::MessageSquarePlus,
            Self::Instrument(Sound::Audio) => Glyph::AudioLines,
            Self::Instrument(Sound::Keys) => Glyph::Piano,
            Self::Instrument(Sound::Bass) => Glyph::Bass,
            Self::Instrument(Sound::Lead) => Glyph::Lead,
            Self::Instrument(Sound::Pad) => Glyph::Layers,
            Self::Instrument(Sound::Pluck) => Glyph::Guitar,
            Self::Instrument(Sound::Bell) => Glyph::Bell,
            Self::Instrument(Sound::Drums) => Glyph::Drum,
        }
    }
}

struct Sheet {
    px: usize,
    texture: TextureHandle,
}
fn nearest(density: f32) -> (usize, &'static [u8]) {
    let miss = |px: usize| (px as f32 - SIZE * density).abs();
    SHEETS
        .into_iter()
        .min_by(|a, b| miss(a.0).total_cmp(&miss(b.0)))
        .expect("icon sheets")
}
/// Decoded on first use at a display scale, then kept by that egui context.
fn sheet(ctx: &Context, density: f32) -> Arc<Sheet> {
    let (px, png) = nearest(density);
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
    paint(p, at, i, c);
}
/// An icon that heads a panel or a row, a third larger than the ones inside keys.
pub fn heading_icon(p: &Painter, at: Pos2, i: Icon, c: Color32) {
    paint_scaled(p, at, i, c, 4. / 3.);
}

pub(super) fn paint(p: &Painter, at: Pos2, i: Icon, c: Color32) -> Rect {
    paint_scaled(p, at, i, c, 1.)
}
fn paint_scaled(p: &Painter, at: Pos2, i: Icon, c: Color32, scale: f32) -> Rect {
    let density = p.pixels_per_point();
    let sheet = sheet(p.ctx(), density * scale);
    let cell = vec2(1. / GRID[0] as f32, 1. / GRID[1] as f32);
    let n = i.glyph() as usize;
    let corner = vec2((n % GRID[0]) as f32, (n / GRID[0]) as f32) * cell;
    let uv = Rect::from_min_size(corner.to_pos2(), cell);
    let rect = place(at, sheet.px, density);
    p.image(sheet.texture.id(), rect, uv, c);
    rect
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
                    sheet.get_pixel(x as u32, y as u32).0[0] > 150
                });
                assert!(ink, "glyph {n} is blank at {px}px");
            }
        }
    }
    #[test]
    fn mirrored_glyphs_stay_pixel_symmetric_at_every_size() {
        for (px, png) in SHEETS {
            let sheet = image::load_from_memory(png).unwrap().into_luma8();
            let at = |glyph: Glyph, x: usize, y: usize| {
                let n = glyph as usize;
                let (left, top) = (n % GRID[0] * px, n / GRID[0] * px);
                sheet.get_pixel((left + x) as u32, (top + y) as u32).0[0]
            };
            for (a, b) in [
                (Glyph::SkipBack, Glyph::SkipForward),
                (Glyph::Undo, Glyph::Redo),
                (Glyph::ChevronLeft, Glyph::ChevronRight),
                (Glyph::Plus, Glyph::Plus),
                (Glyph::X, Glyph::X),
                (Glyph::Pause, Glyph::Pause),
                (Glyph::Mic, Glyph::Mic),
                (Glyph::Stop, Glyph::Stop),
                (Glyph::Ellipsis, Glyph::Ellipsis),
                (Glyph::ArrowUp, Glyph::ArrowUp),
            ] {
                for i in 0..px * px {
                    let (x, y) = (i % px, i / px);
                    let miss = at(a, x, y).abs_diff(at(b, px - 1 - x, y));
                    assert!(miss < 2, "glyph {} leans at {px}px", a as usize);
                }
            }
        }
    }
    #[test]
    fn glyphs_land_on_physical_pixels_near_their_anchor() {
        for density in [1., 1.1, 1.25, 1.5, 1.75, 2., 2.25, 3.] {
            let px = nearest(density).0;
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
