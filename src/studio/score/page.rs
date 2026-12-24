//! Draws the finished page. Everything moves by whole pixels together, so
//! notes, lines and words never drift against each other while it scrolls.
use super::{
    chords::Diagram,
    follow::Turner,
    layout::{ACROSS, Beam, DIAGRAM, Ink, Mark, Page, Row, Staff, fret_width},
    *,
};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// Room above the first staff for bar numbers and sections, in staff spaces.
const HEADER: f32 = 4.9;
/// The smallest bar number, in points.
const LABEL: f32 = 9.;
/// Where the key signature starts, after the clef.
const CLEF: f32 = 4.2;

pub(super) struct Pen<'a> {
    pub p: &'a Painter,
    pub ink: Color32,
    pub soft: Color32,
    pub paper: Color32,
    pub u: f32,
    /// Physical pixels in a point.
    pub ppp: f32,
    /// Chord diagrams in plain lines, which print well.
    pub plain: bool,
    pub shapes: RefCell<Vec<Shape>>,
    pub glyphs: RefCell<HashMap<char, Arc<Galley>>>,
}
impl Pen<'_> {
    pub fn add(&self, shape: impl Into<Shape>) {
        self.shapes.borrow_mut().push(shape.into());
    }
    fn snap(&self, v: f32) -> f32 {
        (v * self.ppp).round() / self.ppp
    }
    pub fn center(&self, g: Arc<Galley>, x: f32, y: f32) {
        if g.mesh_bounds.is_positive() {
            let at = crate::skin::glyph_origin(&g, pos2(x, y), Align::Center);
            self.add(epaint::TextShape::new(at, g, self.ink));
        }
    }
    pub fn symbol(&self, ch: char, x: f32, y: f32) {
        let mut glyphs = self.glyphs.borrow_mut();
        let g = glyphs.entry(ch).or_insert_with(|| self.sized(ch, 4.));
        self.center(g.clone(), x, y);
    }
    fn sized(&self, ch: char, size: f32) -> Arc<Galley> {
        let font = FontId::new(size * self.u, FontFamily::Name("notation".into()));
        self.p.layout_no_wrap(ch.into(), font, self.ink)
    }
    pub fn words(&self, text: &str, size: f32, color: Color32) -> Arc<Galley> {
        let font = FontId::proportional(size * self.u);
        self.p.layout_no_wrap(text.into(), font, color)
    }
    /// A crisp line along a pixel row or column. Others are smoothed.
    pub fn line(&self, a: Pos2, b: Pos2, width: f32, color: Color32) {
        let w = (width * self.u * self.ppp).round().max(1.) / self.ppp;
        let rect = if (a.y - b.y).abs() < 1e-3 {
            let y = self.snap(a.y - w / 2.);
            Rect::from_min_max(pos2(a.x.min(b.x), y), pos2(a.x.max(b.x), y + w))
        } else if (a.x - b.x).abs() < 1e-3 {
            let x = self.snap(a.x - w / 2.);
            Rect::from_min_max(pos2(x, a.y.min(b.y)), pos2(x + w, a.y.max(b.y)))
        } else {
            self.add(Shape::line_segment([a, b], Stroke::new(w, color)));
            return;
        };
        self.add(Shape::rect_filled(rect, 0., color));
    }
    fn digits(&self, sig: Signature, x: f32, y: f32) {
        for (i, n) in [sig.numerator, sig.denominator].iter().enumerate() {
            let digits: Vec<_> = n
                .to_string()
                .bytes()
                .map(|ch| char::from_u32(0xe080 + u32::from(ch - b'0')).unwrap())
                .map(|ch| (ch, self.sized(ch, 4.).mesh_bounds.width()))
                .collect();
            let gap = 0.14 * self.u;
            let wide: f32 = digits.iter().map(|d| d.1 + gap).sum::<f32>() - gap;
            let mut left = x - wide / 2.;
            for (ch, width) in digits {
                self.symbol(ch, left + width / 2., y + (-3. + i as f32 * 2.) * self.u);
                left += width + gap;
            }
        }
    }
    fn clef(&self, staff: &Staff, octaves: i32, x: f32, y: f32) {
        let u = self.u;
        if staff.strings > 0 {
            let size = staff.height() / 3.;
            for (i, letter) in ["T", "A", "B"].iter().enumerate() {
                let g = self.words(letter, size * 1.05, self.ink);
                self.center(g, x, y - (2.5 - i as f32) * size * u);
            }
            return;
        }
        let (_, sign, line, _) = staff.clef.info();
        let (ch, adjust) = match sign {
            "G" => ('\u{e050}', -0.875),
            "F" => ('\u{e062}', 0.746),
            "C" => ('\u{e05c}', 0.),
            _ => ('\u{e069}', 0.),
        };
        self.symbol(ch, x, y + (1. - line as f32 + adjust) * u);
        if octaves != 0 {
            let below = if sign == "G" { 2.4 } else { 0.9 };
            let y = y + u * if octaves > 0 { below } else { -6.4 };
            self.center(self.sized('\u{e088}', 2.2), x, y);
        }
    }
    /// Sharps or flats, or the naturals that take them back.
    fn key(&self, clef: Clef, f: i32, cancel: bool, x: f32, y: f32) {
        let bottom = clef.info().3;
        for i in 0..f.unsigned_abs() as usize {
            let degree = if f > 0 {
                [3, 0, 4, 1, 5, 2, 6][i]
            } else {
                [6, 2, 5, 1, 4, 0, 3][i]
            };
            let mut h = (degree - bottom).rem_euclid(7);
            if h < if f > 0 { 3 } else { 1 } {
                h += 7
            }
            if h == 3 && i == 0 && f > 0 {
                h += 7
            }
            let (ch, lift) = match (cancel, f > 0) {
                (true, _) => ('\u{e261}', 0.),
                (_, true) => ('\u{e262}', 0.),
                _ => ('\u{e260}', 0.52),
            };
            self.symbol(
                ch,
                x + i as f32 * self.u,
                y - (h as f32 * 0.5 + lift) * self.u,
            );
        }
    }
    fn beam(&self, b: &Beam, x: &dyn Fn(i32) -> f32, y: f32) {
        let u = self.u;
        let at: Vec<f32> = b.stems.iter().map(|s| x(s.tick) + b.dx * u).collect();
        let (first, last) = (at[0], at[at.len() - 1]);
        let tip = |x: f32| y + u * (b.from + (b.to - b.from) * (x - first) / (last - first));
        for (s, &x) in b.stems.iter().zip(&at) {
            self.line(pos2(x, y + s.y * u), pos2(x, tip(x)), 0.125, self.ink);
        }
        let half = 0.0625 * u;
        let bar = |level: u8, a: f32, b_: f32| {
            let shift = -b.dir * f32::from(level) * 0.75 * u;
            let thick = -b.dir * 0.5 * u;
            let (a, z) = (a - half, b_ + half);
            let (ya, yz) = (tip(a) + shift, tip(z) + shift);
            let mut points = vec![
                pos2(a, ya),
                pos2(z, yz),
                pos2(z, yz + thick),
                pos2(a, ya + thick),
            ];
            if thick < 0. {
                points.reverse();
            }
            self.add(Shape::convex_polygon(points, self.ink, Stroke::NONE));
        };
        let most = b.stems.iter().map(|s| s.levels).max().unwrap_or(1);
        for level in 0..most {
            let mut i = 0;
            while i < at.len() {
                let n = b.stems[i..].iter().take_while(|s| s.levels > level).count();
                match n {
                    0 => {}
                    1 => {
                        // A short stub leans towards the note it belongs with.
                        let to = if i == 0 { 1.1 } else { -1.1 };
                        let end = at[i] + to * u;
                        bar(level, at[i].min(end), at[i].max(end));
                    }
                    _ => bar(level, at[i], at[i + n - 1]),
                }
                i += n.max(1);
            }
        }
        if let Some(count) = b.count {
            let x = (first + last) / 2.;
            let g = self.words(count, 1.4, self.ink);
            self.center(g, x, tip(x) + b.dir * 0.95 * u);
        }
    }
    /// One bar of one staff. `next` is where the music goes on after the bar.
    fn bar(&self, staff: &Staff, marks: &[Mark], x: &dyn Fn(i32) -> f32, ends: Ends, y: f32) {
        let u = self.u;
        for m in marks {
            let at = pos2(x(m.tick) + m.dx * u, y + m.y * u);
            match &m.ink {
                Ink::Glyph(ch) => self.symbol(*ch, at.x, at.y),
                Ink::Silence => self.symbol('\u{e4e3}', ends.middle, at.y),
                Ink::Dot => self.add(Shape::circle_filled(at, 0.18 * u, self.ink)),
                Ink::Ring => {
                    let stroke = Stroke::new((u * 0.13).max(1.), self.ink);
                    self.add(Shape::circle_stroke(at, 0.33 * u, stroke));
                }
                Ink::Line {
                    tick,
                    dx,
                    y: to,
                    width,
                } => self.line(at, pos2(x(*tick) + dx * u, y + to * u), *width, self.ink),
                Ink::Tie { tick, bend } => {
                    let to = if *tick >= ends.len {
                        ends.next
                    } else {
                        x(*tick)
                    };
                    let b = pos2(to - 0.45 * u, at.y);
                    if b.x > at.x {
                        let middle = at.lerp(b, 0.5) + vec2(0., bend * 1.6 * u);
                        self.add(epaint::QuadraticBezierShape::from_points_stroke(
                            [at, middle, b],
                            false,
                            Color32::TRANSPARENT,
                            Stroke::new((u * 0.15).max(1.), self.ink),
                        ));
                    }
                }
                Ink::Beam(b) => self.beam(b, x, y),
                Ink::Text { text, size, soft } => {
                    let color = if *soft { self.soft } else { self.ink };
                    self.center(self.words(text, *size, color), at.x, at.y);
                }
                Ink::Fret { text: fret, held } => {
                    // The string pauses behind its number.
                    let size = vec2(fret_width(fret), 1.1) * u;
                    self.add(Shape::rect_filled(
                        Rect::from_center_size(at, size),
                        0.,
                        self.paper,
                    ));
                    let color = if *held { self.soft } else { self.ink };
                    self.center(self.words(fret, 1.6, color), at.x, at.y);
                }
                Ink::Name(row, name) => {
                    let y = y + (staff.floor + *row as f32 * 1.35 + 0.4) * u;
                    self.center(self.words(name, 1.15, self.soft), at.x, y);
                }
            }
        }
    }
    fn bold(&self, text: &str, size: f32, color: Color32) -> Arc<Galley> {
        self.p
            .layout_no_wrap(text.into(), bold(size * self.u), color)
    }
    /// A chord or note name, centered. Its flats and sharps are engraved, since
    /// the text fonts have none.
    fn named(&self, name: &str, font: FontId, color: Color32, at: Pos2) {
        let size = font.size;
        let text = |s: &str| self.p.layout_no_wrap(s.into(), font.clone(), color);
        let (gap, middle) = (size * 0.05, text("E").mesh_bounds.center().y);
        let mut pieces = vec![];
        let mut wide = 0.;
        for piece in name.split_inclusive(['♭', '♯']) {
            let plain = piece.trim_end_matches(['♭', '♯']);
            if !plain.is_empty() {
                let g = text(plain);
                let w = g.mesh_bounds.width();
                pieces.push((g, wide, None));
                wide += w + gap;
            }
            // A flat stands on the baseline. A sharp centers on the letters.
            let (ch, lift) = match piece.chars().last() {
                Some('♭') => ('\u{e260}', 0.1),
                Some('♯') => ('\u{e262}', 0.),
                _ => continue,
            };
            let notation = FontId::new(size * 1.12, FontFamily::Name("notation".into()));
            let g = self.p.layout_no_wrap(ch.into(), notation, color);
            let w = g.mesh_bounds.width();
            pieces.push((g, wide, Some(lift * size)));
            wide += w + gap;
        }
        let left = at.x - (wide - gap) / 2.;
        for (g, x, sign) in pieces {
            let ink = g.mesh_bounds;
            let y = match sign {
                Some(lift) => at.y - lift - ink.center().y,
                None => at.y - middle,
            };
            let origin = pos2(left + x - ink.left(), y);
            self.add(epaint::TextShape::new(origin, g, color));
        }
    }
    /// How to hold a chord: a piece of the neck, upright, with its name on top.
    /// The wood, frets and strings follow the chord charts of Music Theory Workbook.
    fn diagram(&self, d: &Diagram, open: &[u8], x: f32, top: f32, tint: Color32) {
        const NUT: f32 = 4.2;
        const NECK: f32 = 7.2;
        let u = self.u;
        self.named(&d.title(), bold(2.3 * u), self.ink, pos2(x, top + 1.1 * u));
        if d.again {
            return;
        }
        let n = d.strings.len();
        let (step, first) = (NECK / f32::from(d.rows) * u, top + NUT * u);
        let end = first + NECK * u;
        // The lowest string is on the left, as the player sees it.
        let across = |i: usize| x + ((n - 1) as f32 / 2. - i as f32) * ACROSS * u;
        let (left, right) = (across(n - 1) - 0.7 * u, across(0) + 0.7 * u);
        let down = |fret: u8| first + (f32::from(fret + 1 - d.base) - 0.5) * step;

        // Rosewood, darker toward the high strings.
        let neck = Rect::from_min_max(pos2(left, first), pos2(right, end));
        if self.plain {
            self.plain_neck(d, neck, &across, &down, step, end);
            self.tuning(open, n, &across, end);
            return;
        }
        let dark = Color32::from_rgb(34, 24, 20);
        self.add(Shape::rect_filled(neck.expand(0.14 * u), 0.35 * u, dark));
        let mut wood = Mesh::default();
        for (i, (at, [r, g, b])) in [
            (0., [93, 58, 42]),
            (0.4, [76, 46, 32]),
            (0.75, [60, 35, 23]),
            (1., [83, 50, 35]),
        ]
        .into_iter()
        .enumerate()
        {
            let x = egui::lerp(neck.x_range(), at);
            let color = Color32::from_rgb(r, g, b);
            wood.colored_vertex(pos2(x, neck.top()), color);
            wood.colored_vertex(pos2(x, neck.bottom()), color);
            if i > 0 {
                let k = 2 * i as u32;
                wood.add_triangle(k - 2, k - 1, k);
                wood.add_triangle(k - 1, k, k + 1);
            }
        }
        self.add(Shape::mesh(wood));
        // Pearl dots where a neck has them.
        let pearl = Color32::from_rgb(239, 231, 214).gamma_multiply(0.55);
        for fret in d.base..d.base + d.rows {
            let both = [-ACROSS * u, ACROSS * u];
            let dots: &[f32] = match fret % 12 {
                0 => &both,
                3 | 5 | 7 | 9 => &[0.],
                _ => &[],
            };
            for dx in dots {
                let at = pos2(x + dx, down(fret));
                self.add(Shape::circle_filled(at, 0.3 * u, pearl));
            }
        }
        for i in 1..=d.rows {
            let y = first + f32::from(i) * step;
            let (a, b) = (pos2(left, y), pos2(right, y));
            self.line(a, b, 0.24, Color32::from_rgb(29, 17, 10));
            self.line(a, b, 0.13, Color32::from_rgb(190, 196, 206));
        }
        if d.base == 1 {
            // The nut, cut from bone.
            let nut = Rect::from_x_y_ranges(
                left - 0.14 * u..=right + 0.14 * u,
                self.snap(first - 0.42 * u)..=self.snap(first + 0.06 * u),
            );
            let bone = Color32::from_rgb(239, 232, 216);
            self.add(Shape::rect_filled(nut.expand(0.07 * u), 0.2 * u, dark));
            self.add(Shape::rect_filled(nut, 0.14 * u, bone));
        } else {
            let y = pos2(left, first);
            self.line(
                y,
                pos2(right, first),
                0.13,
                Color32::from_rgb(190, 196, 206),
            );
            let g = self.bold(&format!("{}fr", d.base), 1.35, self.ink);
            self.center(g, left - 1.25 * u, down(d.base));
        }
        for (i, held) in d.strings.iter().enumerate() {
            // Wound strings below, plain steel above.
            let (x, wide) = (across(i), 0.09 + 0.022 * i as f32);
            let mut color = if i >= n / 2 {
                Color32::from_rgb(220, 193, 152)
            } else {
                Color32::from_rgb(233, 237, 242)
            };
            if held.is_none() {
                color = color.gamma_multiply(0.45);
            }
            let shade = Color32::from_rgb(15, 9, 6).gamma_multiply(0.6);
            self.line(pos2(x, first), pos2(x, end), wide + 0.1, shade);
            self.line(pos2(x, first), pos2(x, end), wide, color);
        }
        let r = 0.64 * u;
        let edge = Stroke::new((0.11 * u).max(1.), Color32::from_rgb(20, 22, 26));
        let finger = |finger: u8, at: Pos2| {
            if finger > 0 {
                self.center(self.bold(&finger.to_string(), 1.3, BASE), at.x, at.y);
            }
        };
        let barre = d.barre();
        if let Some((fret, a, b)) = barre {
            let bar = Rect::from_x_y_ranges(
                across(b) - r..=across(a) + r,
                down(fret) - r..=down(fret) + r,
            );
            self.add(Shape::rect_filled(bar, r, tint));
            self.add(Shape::rect_stroke(bar, r, edge, egui::StrokeKind::Middle));
            // One finger, so one number.
            finger(1, bar.center());
        }
        for (i, held) in d.strings.iter().enumerate() {
            let (x, above) = (across(i), first - 1.3 * u);
            let thin = |color| Stroke::new((u * 0.15).max(1.), color);
            match held {
                None => {
                    let r = 0.34 * u;
                    for r in [vec2(r, r), vec2(r, -r)] {
                        let at = pos2(x, above);
                        self.add(Shape::line_segment([at - r, at + r], thin(self.soft)));
                    }
                }
                Some(h) if h.fret == 0 => {
                    let ring = thin(self.ink);
                    self.add(Shape::circle_stroke(pos2(x, above), 0.4 * u, ring));
                }
                Some(h) if barre.is_some_and(|b| b.0 == h.fret && h.finger == 1) => {}
                Some(h) => {
                    let at = pos2(x, down(h.fret));
                    self.add(Shape::circle_filled(at, r, tint));
                    self.add(Shape::circle_stroke(at, r, edge));
                    finger(h.finger, at);
                }
            }
        }
        self.tuning(open, n, &across, end);
    }
    /// What each string is tuned to, which matters most when it is not standard.
    fn tuning(&self, open: &[u8], n: usize, across: &dyn Fn(usize) -> f32, end: f32) {
        let u = self.u;
        for (i, note) in open.iter().enumerate().take(n) {
            const LETTERS: [&str; 12] = [
                "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
            ];
            let (font, at) = (FontId::proportional(1.15 * u), pos2(across(i), end + u));
            self.named(LETTERS[usize::from(note % 12)], font, self.soft, at);
        }
    }
    fn plain_neck(
        &self,
        d: &Diagram,
        neck: Rect,
        across: &dyn Fn(usize) -> f32,
        down: &dyn Fn(u8) -> f32,
        step: f32,
        end: f32,
    ) {
        let (u, n, first) = (self.u, d.strings.len(), neck.top());
        let (left, right) = (across(n - 1), across(0));
        for i in 0..=d.rows {
            let y = first + f32::from(i) * step;
            let wide = if i == 0 && d.base == 1 { 0.45 } else { 0.1 };
            self.line(pos2(left, y), pos2(right, y), wide, self.ink);
        }
        if d.base > 1 {
            let g = self.bold(&format!("{}fr", d.base), 1.35, self.ink);
            self.center(g, left - 1.6 * u, down(d.base));
        }
        for i in 0..n {
            self.line(pos2(across(i), first), pos2(across(i), end), 0.1, self.ink);
        }
        let r = 0.64 * u;
        let number = |finger: u8, at: Pos2| {
            if finger > 0 {
                self.center(self.bold(&finger.to_string(), 1.3, self.paper), at.x, at.y);
            }
        };
        let barre = d.barre();
        if let Some((fret, a, b)) = barre {
            let bar = Rect::from_x_y_ranges(
                across(b) - r..=across(a) + r,
                down(fret) - r..=down(fret) + r,
            );
            self.add(Shape::rect_filled(bar, r, self.ink));
            number(1, bar.center());
        }
        for (i, held) in d.strings.iter().enumerate() {
            let above = pos2(across(i), first - 1.3 * u);
            let thin = Stroke::new(u * 0.13, self.ink);
            match held {
                None => {
                    let r = 0.34 * u;
                    for r in [vec2(r, r), vec2(r, -r)] {
                        self.add(Shape::line_segment([above - r, above + r], thin));
                    }
                }
                Some(h) if h.fret == 0 => self.add(Shape::circle_stroke(above, 0.4 * u, thin)),
                Some(h) if barre.is_some_and(|b| b.0 == h.fret && h.finger == 1) => {}
                Some(h) => {
                    let at = pos2(across(i), down(h.fret));
                    self.add(Shape::circle_filled(at, r, self.ink));
                    number(h.finger, at);
                }
            }
        }
    }
    pub fn flush(self) {
        self.p.extend(self.shapes.into_inner());
    }
}
struct Ends {
    len: i32,
    next: f32,
    middle: f32,
}

/// Where each staff of each row starts, in points from the top.
pub(super) struct Lane {
    top: f32,
    base: Vec<f32>,
    pub bottom: f32,
}
impl Lane {
    /// The bottom line of the first staff.
    pub fn first(&self) -> f32 {
        self.base[0]
    }
    pub fn scaled(&self, by: f32) -> Self {
        Self {
            top: self.top * by,
            base: self.base.iter().map(|y| y * by).collect(),
            bottom: self.bottom * by,
        }
    }
}
pub(super) fn lanes(rows: &[Arc<Row>], u: f32, snap: &dyn Fn(f32) -> f32) -> Vec<Lane> {
    let mut at = (HEADER * u).max(2.9 * LABEL);
    rows.iter()
        .map(|row| {
            let top = at;
            let base = (row.staves.iter())
                .map(|s| {
                    let y = snap(at + s.top * u);
                    at = y + s.bottom * u;
                    y
                })
                .collect();
            Lane {
                top,
                base,
                bottom: at,
            }
        })
        .collect()
}
/// The track and its instrument beside each staff.
pub(super) fn titles(
    painter: &Painter,
    rows: &[Arc<Row>],
    tracks: &[(&Part, &Track)],
    sizes: [f32; 2],
    [ink, soft]: [Color32; 2],
) -> Vec<Vec<Arc<Galley>>> {
    rows.iter()
        .zip(tracks)
        .map(|(row, (part, t))| {
            let tuning = row.tuning.map(|t| format!("{} · {t}", part.instrument));
            let detail = tuning.unwrap_or_else(|| part.instrument.clone());
            [(t.name.clone(), ink), (detail, soft)]
                .into_iter()
                .zip(sizes)
                .map(|((text, color), size)| {
                    painter.layout_no_wrap(text, FontId::proportional(size), color)
                })
                .collect()
        })
        .collect()
}
/// The width of the clef and the most sharps or flats, without a meter.
pub(super) fn signs(rows: &[Arc<Row>], bars: std::ops::Range<usize>) -> f32 {
    let most = (rows.iter())
        .flat_map(|r| &r.fifths[bars.clone()])
        .map(|f| f.abs())
        .max();
    CLEF + most.unwrap_or(0) as f32
}

/// A line of music and where it goes: the whole song while it scrolls, or a few
/// bars on a printed page.
pub(super) struct Strip<'a> {
    pub page: &'a Page,
    /// The first bar here, counted in the staves, and the length of the one before.
    pub skip: usize,
    pub before: i32,
    pub lanes: &'a [Lane],
    pub tracks: &'a [(&'a Part, &'a Track)],
    pub titles: &'a [Vec<Arc<Galley>>],
    /// The bars to draw.
    pub seen: std::ops::Range<usize>,
    pub top: f32,
    /// The left edge, where the staves start, then where the music does.
    pub left: f32,
    pub staff: f32,
    pub edge: f32,
    pub right: f32,
    /// Where the page starts, before any scrolling.
    pub origin: f32,
    pub visible: Rangef,
    pub printed: bool,
    /// Whether the meter stands at the start.
    pub meter: bool,
    /// Ends the piece.
    pub finish: bool,
}
impl Strip<'_> {
    /// `score` slides under `fixed`, and `names` keeps to the left of both.
    pub fn draw(&self, score: &Pen, fixed: &Pen, names: &Pen, p: &Project) {
        let (u, ink, soft, page) = (score.u, score.ink, score.soft, self.page);
        let on = |x: f32| self.origin + x * u;
        if self.printed && self.lanes.len() > 1 {
            // One line ties the staves of a score together.
            let foot = self.lanes[self.lanes.len() - 1].base.last().unwrap();
            let height = page.rows[0].staves[0].height() * u;
            let top = self.top + self.lanes[0].base[0] - height;
            let x = self.staff;
            fixed.line(pos2(x, top), pos2(x, self.top + foot), 0.13, ink);
        }
        for (((lane, row), (part, t)), title) in
            (self.lanes.iter().zip(&page.rows).zip(self.tracks)).zip(self.titles)
        {
            if self.top + lane.bottom < self.visible.min || self.top + lane.top > self.visible.max {
                continue;
            }
            let head = self.top + lane.base[0];
            let foot = self.top + lane.base[lane.base.len() - 1];
            let top = head - row.staves[0].height() * u;
            let place = p.tracks.iter().position(|t| t.id.0 == part.id);
            let tint = track_ink(tint(t.tint, color(place.unwrap_or(0))));
            for (staff, base) in row.staves.iter().zip(&lane.base) {
                let y = self.top + base;
                let (n, gap) = staff.lines();
                for j in 0..n {
                    let y = y - j as f32 * gap * u;
                    let color = if self.printed {
                        ink
                    } else {
                        soft.gamma_multiply(0.64)
                    };
                    score.line(pos2(self.edge, y), pos2(self.right, y), 0.09, color);
                    fixed.line(pos2(self.staff, y), pos2(self.edge, y), 0.09, color);
                }
                if self.printed && self.skip > 0 {
                    self.held_over(score, staff, y);
                }
                for i in self.seen.clone() {
                    let b = &page.bars[i];
                    let after = page.bars.get(i + 1);
                    let ends = Ends {
                        len: b.len,
                        next: on(after.map_or(b.right, |n| n.start())),
                        middle: on((b.start() - 0.75 + b.right) / 2.),
                    };
                    for (tick, d) in staff.chords(i + self.skip) {
                        let top = y - (staff.top - 0.4) * u;
                        debug_assert!(staff.top > DIAGRAM);
                        score.diagram(d, staff.open, on(b.at(*tick)), top, tint);
                    }
                    let marks = staff.marks(i + self.skip);
                    score.bar(staff, marks, &|tick| on(b.at(tick)), ends, y);
                    if i > 0 && b.change {
                        self.change(score, row, staff, i, y);
                    }
                }
            }
            for i in self.seen.clone() {
                let x = on(page.bars[i].right);
                if self.finish && i + 1 == page.bars.len() {
                    score.line(pos2(x - 0.75 * u, top), pos2(x - 0.75 * u, foot), 0.13, ink);
                    score.line(pos2(x - 0.22 * u, top), pos2(x - 0.22 * u, foot), 0.45, ink);
                } else {
                    score.line(pos2(x, top), pos2(x, foot), 0.13, ink);
                }
            }
            self.signature(fixed, row, part, |i| self.top + lane.base[i]);
            let x = self.staff;
            let width = if row.staves.len() > 1 { 0.3 } else { 0.13 };
            fixed.line(pos2(x, top), pos2(x, foot), width, ink);
            let middle = (top + foot) / 2.;
            let tall: f32 = title.iter().map(|g| g.size().y).sum();
            let mut y = middle - tall / 2.;
            for g in title {
                // Long names keep their start.
                let x = (x - u - g.size().x).max(self.left);
                names.add(epaint::TextShape::new(pos2(x, y), g.clone(), ink));
                y += g.size().y;
            }
        }
    }
    /// Ties that began on the line before end here.
    fn held_over(&self, score: &Pen, staff: &Staff, y: f32) {
        let u = score.u;
        let to = self.origin + self.page.bars[self.seen.start].start() * u - 0.45 * u;
        for m in staff.marks(self.skip - 1) {
            if let Ink::Tie { tick, bend } = m.ink
                && tick >= self.before
            {
                let (a, b) = (pos2(to - 1.5 * u, y + m.y * u), pos2(to, y + m.y * u));
                let middle = a.lerp(b, 0.5) + vec2(0., bend * u);
                score.add(epaint::QuadraticBezierShape::from_points_stroke(
                    [a, middle, b],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new((u * 0.15).max(0.5), score.ink),
                ));
            }
        }
    }
    /// A new key or meter inside the line.
    fn change(&self, score: &Pen, row: &Row, staff: &Staff, i: usize, y: f32) {
        let (b, before) = (&self.page.bars[i], &self.page.bars[i - 1]);
        let on = |x: f32| self.origin + x * score.u;
        let (now, was) = (row.fifths[i + self.skip], row.fifths[i + self.skip - 1]);
        let after = now.abs().max(was.abs()) as f32;
        if staff.strings > 0 {
            if row.staves.len() == 1 && b.sig != before.sig {
                // Lined up with the parts that show a key.
                let y = y - staff.meter_lift() * score.u;
                score.digits(b.sig, on(b.left + after + 2.), y);
            }
            return;
        }
        if now != was {
            let cancel = now == 0;
            let f = if cancel { was } else { now };
            score.key(staff.clef, f, cancel, on(b.left + 1.1), y);
        }
        if b.sig != before.sig {
            score.digits(b.sig, on(b.left + after + 2.), y);
        }
    }
    /// The clef, key and meter in force at the left edge.
    fn signature(&self, pen: &Pen, row: &Row, part: &Part, y: impl Fn(usize) -> f32) {
        let mut bar = self.seen.start;
        if !self.printed {
            let bars = &self.page.bars;
            bar = bars.partition_point(|b| self.origin + b.right * pen.u < self.edge);
            bar = bar.min(bars.len() - 1);
        }
        let f = row.fifths[bar + self.skip];
        for (i, staff) in row.staves.iter().enumerate() {
            pen.clef(staff, part.octaves(), self.staff + 1.9 * pen.u, y(i));
            let after = CLEF + f.abs() as f32 + 1.1;
            let x = self.staff + after * pen.u;
            let sig = self.page.bars[bar].sig;
            if staff.strings == 0 {
                pen.key(staff.clef, f, false, self.staff + CLEF * pen.u, y(i));
                if self.meter {
                    pen.digits(sig, x, y(i));
                }
            } else if row.staves.len() == 1 && self.meter {
                pen.digits(sig, x, y(i) - staff.meter_lift() * pen.u);
            }
        }
    }
}

/// Whether the musician scrolled the page away from the song.
#[derive(Clone, Copy, Default)]
struct Loose {
    free: bool,
    seen: bool,
    offset: f32,
    turner: Turner,
}

/// Returns the beat that was clicked.
pub(super) fn show(
    ui: &mut Ui,
    p: &Project,
    o: &Score,
    title: &str,
    beat: f32,
    playing: bool,
) -> Option<f32> {
    let (paper, ink, soft) = if o.paper {
        (
            Color32::from_rgb(250, 248, 241),
            Color32::from_rgb(31, 32, 41),
            Color32::from_rgb(79, 84, 98),
        )
    } else {
        (BASE, FG, DIM)
    };
    let ppp = ui.ctx().pixels_per_point();
    let u = (10. * o.scale * ppp).round() / ppp;
    let snap = |v: f32| (v * ppp).round() / ppp;
    let height = ui.available_height();
    let width = ui.available_width();
    let sheet = ui.available_rect_before_wrap();
    ui.painter().rect_filled(sheet, 8., paper);
    // egui adds a margin to the scroll viewport for widget shadows. Musical
    // glyphs, ties and ledger lines must stay inside the paper instead.
    ui.set_clip_rect(ui.clip_rect().intersect(sheet.shrink(1.)));
    let inner = sheet.shrink2(vec2(9., 7.));
    ui.horizontal(|ui| {
        ui.add_space(10.);
        ui.label(RichText::new(title).size(19.).strong().color(ink));
        ui.add_space(8.);
        ui.label(
            RichText::new(format!(
                "{} BPM   ·   {}   ·   {}",
                p.clock().bpm_at(beat as f64).round(),
                p.key_at(beat),
                if o.concert {
                    "Concert pitch"
                } else {
                    "Written pitch"
                }
            ))
            .color(soft),
        );
    });
    // Bound geometry even in projects with a very distant last clip.
    let current = p.meter.bar_at(beat);
    let first = if playing && o.follow && (o.first..=o.last).contains(&current) {
        o.first + (current - o.first) / PAGE_BARS * PAGE_BARS
    } else {
        o.first + o.page * PAGE_BARS
    };
    let last = o.last.min(first + PAGE_BARS - 1);
    let page = layout::page(p, o, first, last);
    if o.engraving.busy() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }
    let Some(page) = page else {
        ui.centered_and_justified(|ui| label(ui, "Laying out the page…"));
        return None;
    };
    let tracks: Vec<_> = o.active(p).collect();
    // Names stay readable however small the music is.
    let sizes = [(1.4 * u).max(10.), (1.15 * u).max(8.5)];
    let titles = titles(ui.painter(), &page.rows, &tracks, sizes, [ink, soft]);
    let widest = titles.iter().flatten().map(|g| g.size().x);
    let names = widest.fold(12. * u, |a, w| a.max(w + u + 16.));
    let names = snap(names.min(width * 0.28));
    // Clef, key and meter stay in view. The music slides under them.
    let left = snap(names + (signs(&page.rows, 0..page.bars.len()) + 3.2) * u);
    let view = ((width - left) / u).max(4.);
    let shown = page.bar(current).is_some() && (o.first..=o.last).contains(&current);
    // Scrolling sideways lets go of the song until it runs out of view.
    let loose_id = ui.id().with("loose");
    let mut loose: Loose = ui.data(|d| d.get_temp(loose_id)).unwrap_or_default();
    let room = ui.available_rect_before_wrap();
    let pushed = playing && ui.rect_contains_pointer(room) && {
        let delta = ui.input(|i| i.smooth_scroll_delta);
        delta.x != 0.
    };
    let seen = (loose.offset..loose.offset + view * u).contains(&(page.marker(beat) * u));
    loose.free = playing && (pushed || loose.free && (seen || !loose.seen));
    loose.seen = seen;
    let glide = (playing && o.follow && shown && !loose.free).then(|| {
        let turner = &mut loose.turner;
        let loops = held(p, &page, view, beat);
        if o.even && loops.is_none() {
            let x = page.slide(beat, view);
            turner.place(first, x);
            return x * u;
        }
        let target = loops.unwrap_or_else(|| page.still(beat, view, turner.rest()));
        turner.go(first, target, view, ui.input(|i| i.time)) * u
    });
    let mut area = ScrollArea::both()
        .id_salt(("staves", o.first, o.page))
        .auto_shrink([false, false])
        .max_height((height - 34.).max(90.));
    if let Some(x) = glide {
        area = area.horizontal_scroll_offset(snap(x));
    }
    let mut seek = None;
    let out = area.show_viewport(ui, |ui, view| {
        let lanes = lanes(&page.rows, u, &snap);
        let at = lanes.last().map_or(0., |l| l.bottom);
        let size = vec2(left + page.width * u + 10., at + u);
        let (r, hit) = ui.allocate_exact_size(size, Sense::click());
        let viewport = view.translate(r.min.to_vec2());
        let bounds = inner.intersect(viewport.shrink2(vec2(4., 2.)));
        let painter = ui.painter_at(r.intersect(bounds));
        let edge = snap(viewport.left() + left);
        let music = painter.with_clip_rect(painter.clip_rect().intersect(r.with_min_x(edge)));
        let origin = snap(r.left() + left);
        let on = |x: f32| origin + x * u;
        let pen = |p| Pen {
            p,
            ink,
            soft,
            paper,
            u,
            ppp,
            plain: false,
            shapes: Default::default(),
            glyphs: Default::default(),
        };
        let from = page.bars.partition_point(|b| on(b.right) < edge);
        let to = page
            .bars
            .partition_point(|b| on(b.left) <= viewport.right());
        let seen = from.saturating_sub(1)..to;
        let score = pen(&music);
        let fixed = pen(&painter);
        let staff = viewport.left() + names;
        let labels = painter.with_clip_rect(
            painter
                .clip_rect()
                .intersect(painter.clip_rect().with_max_x(staff - u * 0.5)),
        );
        let beside = pen(&labels);
        let strip = Strip {
            page: &page,
            skip: 0,
            before: 0,
            lanes: &lanes,
            tracks: &tracks,
            titles: &titles,
            seen,
            top: r.top(),
            left: viewport.left() + 14.,
            staff,
            edge,
            right: on(page.bars[page.bars.len() - 1].right).min(viewport.right()),
            origin,
            visible: viewport.y_range(),
            printed: false,
            meter: true,
            finish: false,
        };
        strip.draw(&score, &fixed, &beside, p);
        beside.flush();
        // Where each row of labels is free again, the lower one first. Starting
        // well before the view keeps every label in its row while it scrolls.
        let mut busy = [f32::NEG_INFINITY; 2];
        for b in &page.bars[from.saturating_sub(64)..to] {
            let mut x = on(b.left) + 0.6 * u;
            let a = p.meter.bar_start(b.number);
            let end = p.meter.bar_end(b.number);
            let marker = p
                .cues
                .iter()
                .find(|c| o.markers && !c.lyric && (a..end).contains(&c.start));
            // A long section name covers the next bar numbers, never the reverse.
            // The next section goes above it, or after both when bars are tiny.
            let level = match busy.iter().position(|end| x >= *end) {
                Some(0) => 0,
                _ if marker.is_none() => continue,
                Some(level) => level,
                None => {
                    let level = usize::from(busy[1] < busy[0]);
                    x = busy[level];
                    level
                }
            };
            let text = marker.map_or_else(
                || b.number.to_string(),
                |c| format!("{}   {}", b.number, c.text),
            );
            let size = (1.35 * u).max(LABEL);
            let g = painter.layout_no_wrap(text, FontId::proportional(size), soft);
            busy[level] = x + g.size().x + u;
            let y = r.top() + size * (2.35 - 1.25 * level as f32) - g.size().y / 2.;
            score.add(epaint::TextShape::new(pos2(x, y), g, soft));
        }
        score.flush();
        fixed.flush();
        if shown {
            // Between whole pixels, so the line itself never trembles.
            let x = match glide {
                Some(x) => {
                    viewport.left() + left + page.marker(beat) * u - x.min(size.x - view.width())
                }
                None => on(page.marker(beat)),
            };
            let half = 0.8;
            let line = Rect::from_x_y_ranges(x - half..=x + half, painter.clip_rect().y_range());
            music.add(Shape::convex_polygon(
                vec![
                    line.left_top(),
                    line.right_top(),
                    line.right_bottom(),
                    line.left_bottom(),
                ],
                if o.paper { Color32::BLACK } else { PLAYHEAD },
                Stroke::NONE,
            ));
        }
        if let Some(pos) = hit.interact_pointer_pos()
            && hit.clicked()
            && pos.x >= edge
        {
            seek = Some(page.beat((pos.x - origin) / u));
        }
    });
    loose.offset = out.state.offset.x;
    if glide.is_none() {
        loose.turner.place(first, loose.offset / u);
    }
    ui.data_mut(|d| d.insert_temp(loose_id, loose));
    seek
}

/// A loop that fits the view needs no scrolling at all.
fn held(p: &Project, page: &Page, view: f32, beat: f32) -> Option<f32> {
    if !(p.loop_start..p.loop_end).contains(&beat) {
        return None;
    }
    let (a, b) = (page.at(p.loop_start), page.at(p.loop_end));
    (p.repeat && b > a && b - a < view * 0.86)
        .then(|| (a - (view - (b - a)) / 2.).clamp(0., (page.width - view).max(0.)))
}

/// The rasterizer loses the first row of an outline that starts exactly on the
/// edge of a pixel, and then fills the rest of the sign.
#[test]
fn every_sign_is_drawn_whole_at_every_size() {
    use ab_glyph::{Font, FontRef, point};
    let font = FontRef::try_from_slice(include_bytes!("notation.ttf")).unwrap();
    for (id, ch) in font.codepoint_ids() {
        let ink = |size: f32| {
            let glyph = id.with_scale_and_position(size, point(0., 0.));
            let mut sum = 0.;
            if let Some(outline) = font.outline_glyph(glyph) {
                outline.draw(|_, _, v| sum += v.clamp(0., 1.));
            }
            sum / size / size
        };
        let whole = ink(300.);
        for size in 10..120 {
            let off = (ink(size as f32) / whole - 1.).abs();
            assert!(whole == 0. || off < 0.12, "{ch:?} at {size}: {off}");
        }
    }
}
