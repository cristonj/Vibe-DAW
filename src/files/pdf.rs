//! A small PDF writer for pages drawn with egui shapes. Lines stay lines and
//! letters stay letters, so a page prints sharply and its text can be searched.
use ab_glyph::{Font, FontRef, GlyphId, OutlineCurve};
use anyhow::{Context as _, Result};
use eframe::{
    egui::{Color32, FontDefinitions, FontFamily, Pos2, Rect, Shape, pos2, vec2},
    epaint::{PathShape, QuadraticBezierShape, RectShape, TextShape},
};
use std::{collections::HashMap, fmt::Write as _, io::Write};

/// A font holds this many letters. The next one takes the others.
const CODES: usize = 220;

struct Face {
    data: std::sync::Arc<eframe::egui::FontData>,
}
#[derive(Default)]
struct Letters {
    /// The program that draws each letter, its width and what it says.
    glyphs: Vec<(Vec<u8>, f32, char)>,
}
pub struct Pdf {
    title: String,
    author: String,
    size: [f32; 2],
    /// Drawn units in a point.
    scale: f32,
    families: HashMap<FontFamily, Vec<String>>,
    faces: HashMap<String, Face>,
    known: HashMap<(String, u16), usize>,
    fonts: Vec<Letters>,
    pages: Vec<Vec<u8>>,
}
impl Pdf {
    pub fn new(
        title: &str,
        author: &str,
        size: [f32; 2],
        scale: f32,
        fonts: FontDefinitions,
    ) -> Self {
        Self {
            title: title.into(),
            author: author.into(),
            size,
            scale,
            families: fonts.families.into_iter().collect(),
            faces: (fonts.font_data.into_iter())
                .map(|(name, data)| (name, Face { data }))
                .collect(),
            known: HashMap::new(),
            fonts: vec![],
            pages: vec![],
        }
    }
    pub fn page(&mut self, shapes: Vec<Shape>) -> Result<()> {
        let mut out = String::new();
        // Shapes count down from the top, PDF counts up from the bottom.
        let s = 1. / self.scale;
        writeln!(out, "{} 0 0 {} 0 {} cm", num(s), num(-s), num(self.size[1]))?;
        writeln!(out, "1 J 1 j")?;
        for shape in shapes {
            self.shape(&mut out, shape)?;
        }
        self.pages.push(out.into_bytes());
        Ok(())
    }
    fn shape(&mut self, out: &mut String, shape: Shape) -> Result<()> {
        match shape {
            Shape::Vec(all) => {
                for shape in all {
                    self.shape(out, shape)?;
                }
            }
            Shape::Text(text) => self.text(out, &text)?,
            Shape::Rect(r) => rect(out, &r)?,
            Shape::Path(path) => polygon(out, &path)?,
            Shape::LineSegment { points, stroke } => {
                line(out, stroke.width, stroke.color)?;
                at(out, points[0], "m")?;
                at(out, points[1], "l")?;
                out.push_str("S\n");
            }
            Shape::Circle(c) => {
                let r = Rect::from_center_size(c.center, vec2(c.radius, c.radius) * 2.);
                let end = paint(out, c.fill, c.stroke.width, c.stroke.color)?;
                outline(out, r, c.radius)?;
                out.push_str(end);
            }
            Shape::QuadraticBezier(curve) => bend(out, &curve)?,
            _ => {}
        }
        Ok(())
    }
    fn text(&mut self, out: &mut String, text: &TextShape) -> Result<()> {
        // One text has one font and color here.
        let Some(section) = text.galley.job.sections.first() else {
            return Ok(());
        };
        let format = &section.format;
        for row in &text.galley.rows {
            for glyph in &row.glyphs {
                let mut color = text.override_text_color.unwrap_or(format.color);
                if color == Color32::PLACEHOLDER {
                    color = text.fallback_color;
                }
                let font = &format.font_id;
                let Some((slot, tweak)) = self.letter(&font.family, glyph.chr)? else {
                    continue;
                };
                let size = font.size * tweak.scale;
                let drop = font.size * tweak.y_offset_factor + tweak.y_offset;
                let at = text.pos + row.pos.to_vec2() + glyph.pos.to_vec2() + vec2(0., drop);
                let (font, code) = (slot / CODES, slot % CODES);
                fill(out, color)?;
                // Text is drawn upright again.
                writeln!(
                    out,
                    "BT /F{font} 1 Tf {} 0 0 {} {} {} Tm <{:02x}> Tj ET",
                    num(size),
                    num(-size),
                    num(at.x),
                    num(at.y),
                    code + 1
                )?;
            }
        }
        Ok(())
    }
    /// Where this letter is kept, drawing it the first time.
    fn letter(
        &mut self,
        family: &FontFamily,
        ch: char,
    ) -> Result<Option<(usize, eframe::egui::FontTweak)>> {
        let names = self.families.get(family).context("Unknown font")?;
        for name in names {
            let face = &self.faces[name];
            let font = FontRef::try_from_slice_and_index(&face.data.font, face.data.index)?;
            let id = font.glyph_id(ch);
            if id == GlyphId(0) {
                continue;
            }
            let key = (name.clone(), id.0);
            if let Some(&slot) = self.known.get(&key) {
                return Ok(Some((slot, face.data.tweak)));
            }
            let em = font.units_per_em().context("Broken font")?;
            let width = font.h_advance_unscaled(id) / em;
            let glyph = (drawing(&font, id, em, width)?, width, ch);
            let tweak = face.data.tweak;
            if self.fonts.last().is_none_or(|f| f.glyphs.len() == CODES) {
                self.fonts.push(Letters::default());
            }
            let last = self.fonts.len() - 1;
            self.fonts[last].glyphs.push(glyph);
            let slot = last * CODES + self.fonts[last].glyphs.len() - 1;
            self.known.insert(key, slot);
            return Ok(Some((slot, tweak)));
        }
        Ok(None)
    }
    pub fn write(self, w: &mut impl Write) -> Result<()> {
        let mut file = File::default();
        let (catalog, tree, info) = (file.take(), file.take(), file.take());
        let mut fonts = String::new();
        for (i, font) in self.fonts.iter().enumerate() {
            let id = file.font(font)?;
            write!(fonts, "/F{i} {id} 0 R ")?;
        }
        let mut kids = String::new();
        for page in &self.pages {
            let body = file.stream("", page)?;
            let id = file.add(format!(
                "<</Type/Page/Parent {tree} 0 R/MediaBox[0 0 {} {}]/Resources<</Font<<{fonts}>>>>/Contents {body} 0 R>>",
                num(self.size[0]),
                num(self.size[1]),
            ));
            write!(kids, "{id} 0 R ")?;
        }
        file.set(
            tree,
            format!("<</Type/Pages/Count {}/Kids[{kids}]>>", self.pages.len()),
        );
        file.set(
            catalog,
            format!(
                "<</Type/Catalog/Pages {tree} 0 R/ViewerPreferences<</DisplayDocTitle true>>>>"
            ),
        );
        file.set(
            info,
            format!(
                "<</Title {}/Author {}/Producer(Vibe)>>",
                words(&self.title),
                words(&self.author)
            ),
        );
        file.write(w, catalog, info)
    }
}

#[derive(Default)]
struct File {
    objects: Vec<Vec<u8>>,
}
impl File {
    fn take(&mut self) -> usize {
        self.objects.push(vec![]);
        self.objects.len()
    }
    fn set(&mut self, id: usize, body: String) {
        self.objects[id - 1] = body.into_bytes();
    }
    fn add(&mut self, body: String) -> usize {
        self.objects.push(body.into_bytes());
        self.objects.len()
    }
    fn stream(&mut self, dict: &str, data: &[u8]) -> Result<usize> {
        let mut pack = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
        pack.write_all(data)?;
        let data = pack.finish()?;
        let head = format!(
            "<<{dict}/Filter/FlateDecode/Length {}>>\nstream\n",
            data.len()
        );
        let mut body = head.into_bytes();
        body.extend(data);
        body.extend(b"\nendstream");
        self.objects.push(body);
        Ok(self.objects.len())
    }
    /// Each letter is a little drawing, which every viewer shows alike.
    fn font(&mut self, font: &Letters) -> Result<usize> {
        let (mut procs, mut names, mut widths) = (String::new(), String::new(), String::new());
        let mut says = String::new();
        for (i, (drawing, width, ch)) in font.glyphs.iter().enumerate() {
            let id = self.stream("", drawing)?;
            write!(procs, "/g{i} {id} 0 R ")?;
            write!(names, "/g{i} ")?;
            write!(widths, "{} ", num(width * 1000.))?;
            // Notes and clefs are spaces when somebody copies the text.
            let private = ('\u{e000}'..='\u{f8ff}').contains(ch);
            let ch = if private { ' ' } else { *ch };
            let units: String = ch
                .encode_utf16(&mut [0; 2])
                .iter()
                .map(|u| format!("{u:04x}"))
                .collect();
            writeln!(says, "<{:02x}> <{units}>", i + 1)?;
        }
        let mut map = String::from(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /V def /CMapType 2 def 1 begincodespacerange <00> <ff> endcodespacerange\n",
        );
        let lines: Vec<_> = says.lines().collect();
        for part in lines.chunks(100) {
            writeln!(
                map,
                "{} beginbfchar\n{}\nendbfchar",
                part.len(),
                part.join("\n")
            )?;
        }
        map.push_str("endcmap CMapName currentdict /CMap defineresource pop end end");
        let map = self.stream("", map.as_bytes())?;
        Ok(self.add(format!(
            "<</Type/Font/Subtype/Type3/FontBBox[0 0 0 0]/FontMatrix[0.001 0 0 0.001 0 0]/Resources<<>>/FirstChar 1/LastChar {}/Widths[{widths}]/Encoding<</Type/Encoding/Differences[1 {names}]>>/CharProcs<<{procs}>>/ToUnicode {map} 0 R>>",
            font.glyphs.len()
        )))
    }
    fn write(self, w: &mut impl Write, catalog: usize, info: usize) -> Result<()> {
        let mut at = vec![];
        let mut out = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
        for (i, body) in self.objects.iter().enumerate() {
            at.push(out.len());
            writeln!(out, "{} 0 obj", i + 1)?;
            out.extend(body);
            out.extend(b"\nendobj\n");
        }
        let start = out.len();
        write!(out, "xref\n0 {}\n0000000000 65535 f \n", at.len() + 1)?;
        for at in &at {
            writeln!(out, "{at:010} 00000 n ")?;
        }
        write!(
            out,
            "trailer\n<</Size {}/Root {catalog} 0 R/Info {info} 0 R>>\nstartxref\n{start}\n%%EOF\n",
            at.len() + 1
        )?;
        w.write_all(&out)?;
        Ok(())
    }
}

fn drawing(font: &FontRef, id: GlyphId, em: f32, width: f32) -> Result<Vec<u8>> {
    let k = 1000. / em;
    let mut out = String::new();
    let Some(shape) = font.outline(id) else {
        writeln!(out, "{} 0 d0", num(width * 1000.))?;
        return Ok(out.into_bytes());
    };
    let b = shape.bounds;
    writeln!(
        out,
        "{} 0 {} {} {} {} d1",
        num(width * 1000.),
        num(b.min.x.min(b.max.x) * k),
        num(b.min.y.min(b.max.y) * k),
        num(b.min.x.max(b.max.x) * k),
        num(b.min.y.max(b.max.y) * k)
    )?;
    let mut last = None;
    for curve in shape.curves {
        let (from, to) = match curve {
            OutlineCurve::Line(a, b) => (a, b),
            OutlineCurve::Quad(a, _, b) => (a, b),
            OutlineCurve::Cubic(a, _, _, b) => (a, b),
        };
        let p = |x: f32, y: f32| format!("{} {}", num(x * k), num(y * k));
        if last != Some((from.x, from.y)) {
            writeln!(out, "{} m", p(from.x, from.y))?;
        }
        match curve {
            OutlineCurve::Line(..) => writeln!(out, "{} l", p(to.x, to.y))?,
            OutlineCurve::Quad(a, c, b) => writeln!(
                out,
                "{} {} {} c",
                p(a.x + (c.x - a.x) * 2. / 3., a.y + (c.y - a.y) * 2. / 3.),
                p(b.x + (c.x - b.x) * 2. / 3., b.y + (c.y - b.y) * 2. / 3.),
                p(b.x, b.y)
            )?,
            OutlineCurve::Cubic(_, c, d, b) => {
                writeln!(out, "{} {} {} c", p(c.x, c.y), p(d.x, d.y), p(b.x, b.y))?;
            }
        }
        last = Some((to.x, to.y));
    }
    out.push_str("f\n");
    Ok(out.into_bytes())
}
/// Short, and never in the form 1e-5, which PDF does not know.
fn num(v: f32) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" || text.is_empty() {
        "0".into()
    } else {
        text.into()
    }
}
fn words(text: &str) -> String {
    let units = text.encode_utf16().map(|u| format!("{u:04x}"));
    format!("<feff{}>", units.collect::<String>())
}
fn at(out: &mut String, p: Pos2, op: &str) -> Result<()> {
    writeln!(out, "{} {} {op}", num(p.x), num(p.y))?;
    Ok(())
}
/// Paper is white, so a see-through color is a lighter one.
fn solid(color: Color32) -> [f32; 3] {
    let [r, g, b, a] = color.to_array();
    [r, g, b].map(|c| (f32::from(c) + 255. - f32::from(a)) / 255.)
}
fn fill(out: &mut String, color: Color32) -> Result<()> {
    let [r, g, b] = solid(color);
    writeln!(out, "{} {} {} rg", num(r), num(g), num(b))?;
    Ok(())
}
fn line(out: &mut String, width: f32, color: Color32) -> Result<()> {
    let [r, g, b] = solid(color);
    writeln!(out, "{} w {} {} {} RG", num(width), num(r), num(g), num(b))?;
    Ok(())
}
/// Sets the colors of a path and says how to end it. They go first, because
/// nothing may come between the parts of a path.
fn paint(out: &mut String, inside: Color32, width: f32, edge: Color32) -> Result<&'static str> {
    let (filled, lined) = (inside.a() > 0, width > 0. && edge.a() > 0);
    if filled {
        fill(out, inside)?;
    }
    if lined {
        line(out, width, edge)?;
    }
    Ok(match (filled, lined) {
        (true, true) => "B\n",
        (true, false) => "f\n",
        (false, true) => "S\n",
        (false, false) => "n\n",
    })
}
fn rect(out: &mut String, shape: &RectShape) -> Result<()> {
    let r = shape.rect;
    let corner = f32::from(shape.corner_radius.nw).min(r.width().min(r.height()) / 2.);
    let end = paint(out, shape.fill, shape.stroke.width, shape.stroke.color)?;
    if corner <= 0. {
        writeln!(
            out,
            "{} {} {} {} re",
            num(r.left()),
            num(r.top()),
            num(r.width()),
            num(r.height())
        )?;
    } else {
        outline(out, r, corner)?;
    }
    out.push_str(end);
    Ok(())
}
/// A rectangle with round corners. Large corners make a circle.
fn outline(out: &mut String, r: Rect, corner: f32) -> Result<()> {
    let k = corner * 0.4477;
    let (l, t, right, b) = (r.left(), r.top(), r.right(), r.bottom());
    at(out, pos2(l + corner, t), "m")?;
    for (to, a, z, end) in [
        (
            pos2(right - corner, t),
            pos2(right - k, t),
            pos2(right, t + k),
            pos2(right, t + corner),
        ),
        (
            pos2(right, b - corner),
            pos2(right, b - k),
            pos2(right - k, b),
            pos2(right - corner, b),
        ),
        (
            pos2(l + corner, b),
            pos2(l + k, b),
            pos2(l, b - k),
            pos2(l, b - corner),
        ),
        (
            pos2(l, t + corner),
            pos2(l, t + k),
            pos2(l + k, t),
            pos2(l + corner, t),
        ),
    ] {
        at(out, to, "l")?;
        curve(out, a, z, end)?;
    }
    out.push_str("h\n");
    Ok(())
}
fn curve(out: &mut String, a: Pos2, b: Pos2, to: Pos2) -> Result<()> {
    let n = [a.x, a.y, b.x, b.y, to.x, to.y].map(num);
    writeln!(out, "{} c", n.join(" "))?;
    Ok(())
}
fn polygon(out: &mut String, path: &PathShape) -> Result<()> {
    let Some((first, rest)) = path.points.split_first() else {
        return Ok(());
    };
    let edge = match path.stroke.color {
        eframe::epaint::ColorMode::Solid(color) => color,
        _ => Color32::BLACK,
    };
    let end = paint(out, path.fill, path.stroke.width, edge)?;
    at(out, *first, "m")?;
    for p in rest {
        at(out, *p, "l")?;
    }
    if path.closed {
        out.push_str("h\n");
    }
    out.push_str(end);
    Ok(())
}
fn bend(out: &mut String, shape: &QuadraticBezierShape) -> Result<()> {
    let [a, c, b] = shape.points;
    let edge = match shape.stroke.color {
        eframe::epaint::ColorMode::Solid(color) => color,
        _ => Color32::BLACK,
    };
    let end = paint(out, Color32::TRANSPARENT, shape.stroke.width, edge)?;
    at(out, a, "m")?;
    curve(out, a.lerp(c, 2. / 3.), b.lerp(c, 2. / 3.), b)?;
    out.push_str(end);
    Ok(())
}

#[test]
fn a_page_with_text_and_lines_is_a_whole_pdf() -> Result<()> {
    use eframe::egui::*;
    let ctx = Context::default();
    ctx.set_fonts(crate::skin::fonts());
    let _ = ctx.run(RawInput::default(), |_| {});
    let painter = Painter::new(ctx.clone(), LayerId::background(), Rect::EVERYTHING);
    let words = painter.layout_no_wrap("Café 96".into(), FontId::proportional(80.), Color32::BLACK);
    let mut pdf = Pdf::new("Café", "Ana", [200., 100.], 8., crate::skin::fonts());
    pdf.page(vec![
        TextShape::new(pos2(80., 80.), words, Color32::BLACK).into(),
        Shape::circle_filled(pos2(800., 400.), 40., Color32::BLACK),
    ])?;
    pdf.page(vec![])?;
    let mut out = vec![];
    pdf.write(&mut out)?;
    let text = String::from_utf8_lossy(&out);
    assert!(text.starts_with("%PDF-1.5") && text.ends_with("%%EOF\n"));
    assert!(text.contains("/Count 2") && text.contains("<feff00430061006600e9>"));
    // Every object is where the table says.
    let start: usize = text
        .rsplit("startxref\n")
        .next()
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .parse()?;
    assert!(out[start..].starts_with(b"xref"));
    let table = String::from_utf8_lossy(&out[start..]).into_owned();
    for (i, row) in table
        .lines()
        .skip(3)
        .take_while(|l| l.ends_with("n "))
        .enumerate()
    {
        let at: usize = row[..10].parse()?;
        assert!(out[at..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
    }
    Ok(())
}
