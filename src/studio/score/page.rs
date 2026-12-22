//! Draws the finished page. Everything moves by whole pixels together, so
//! notes, lines and words never drift against each other while it scrolls.
use super::{
    layout::{Beam, Ink, Mark, Page, Row, Staff},
    *,
};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// Room above the first staff for bar numbers and sections, in staff spaces.
const HEADER: f32 = 3.5;
/// Where the key signature starts, after the clef.
const CLEF: f32 = 4.2;

struct Pen<'a> {
    p: &'a Painter,
    ink: Color32,
    soft: Color32,
    paper: Color32,
    u: f32,
    /// Physical pixels in a point.
    ppp: f32,
    shapes: RefCell<Vec<Shape>>,
    glyphs: RefCell<HashMap<char, Arc<Galley>>>,
}
impl Pen<'_> {
    fn add(&self, shape: impl Into<Shape>) {
        self.shapes.borrow_mut().push(shape.into());
    }
    fn snap(&self, v: f32) -> f32 {
        (v * self.ppp).round() / self.ppp
    }
    fn center(&self, g: Arc<Galley>, x: f32, y: f32) {
        if g.mesh_bounds.is_positive() {
            let at = crate::skin::ink_origin(&g, pos2(x, y), Align::Center);
            self.add(epaint::TextShape::new(at, g, self.ink));
        }
    }
    fn symbol(&self, ch: char, x: f32, y: f32) {
        let mut glyphs = self.glyphs.borrow_mut();
        let g = glyphs.entry(ch).or_insert_with(|| self.sized(ch, 4.));
        self.center(g.clone(), x, y);
    }
    fn sized(&self, ch: char, size: f32) -> Arc<Galley> {
        let font = FontId::new(size * self.u, FontFamily::Name("notation".into()));
        self.p.layout_no_wrap(ch.into(), font, self.ink)
    }
    fn words(&self, text: &str, size: f32, color: Color32) -> Arc<Galley> {
        let font = FontId::proportional(size * self.u);
        self.p.layout_no_wrap(text.into(), font, color)
    }
    /// A crisp line along a pixel row or column. Others are smoothed.
    fn line(&self, a: Pos2, b: Pos2, width: f32, color: Color32) {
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
            let digits = n.to_string();
            for (j, ch) in digits.bytes().enumerate() {
                self.symbol(
                    char::from_u32(0xe080 + u32::from(ch - b'0')).unwrap(),
                    x + (j as f32 - (digits.len() - 1) as f32 / 2.) * 1.36 * self.u,
                    y + (-3. + i as f32 * 2.) * self.u,
                );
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
                Ink::Fret(fret) => {
                    // The string pauses behind its number.
                    let size = vec2(0.3 + 0.72 * fret.len() as f32, 1.1) * u;
                    self.add(Shape::rect_filled(
                        Rect::from_center_size(at, size),
                        0.,
                        self.paper,
                    ));
                    self.center(self.words(fret, 1.6, self.ink), at.x, at.y);
                }
                Ink::Name(row, name) => {
                    let y = y + (staff.floor + *row as f32 * 1.35 + 0.4) * u;
                    self.center(self.words(name, 1.15, self.soft), at.x, y);
                }
            }
        }
    }
    fn flush(self) {
        self.p.extend(self.shapes.into_inner());
    }
}
struct Ends {
    len: i32,
    next: f32,
    middle: f32,
}

/// Where each staff of each row starts, in points from the top.
struct Lane {
    top: f32,
    base: Vec<f32>,
    bottom: f32,
}

/// Returns the beat that was clicked.
pub(super) fn show(ui: &mut Ui, p: &Project, o: &Score, beat: f32, playing: bool) -> Option<f32> {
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
        ui.label(RichText::new(&p.name).size(19.).strong().color(ink));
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
    let names = snap((12. * u).min(width * 0.28));
    let most = page
        .rows
        .iter()
        .flat_map(|r| &r.fifths)
        .map(|f| f.abs())
        .max()
        .unwrap_or(0) as f32;
    // Clef, key and meter stay in view. The music slides under them.
    let left = snap(names + (CLEF + most + 3.2) * u);
    let view = ((width - left) / u).max(4.);
    let shown = page.bar(current).is_some() && (o.first..=o.last).contains(&current);
    let glide = (playing && o.follow && shown)
        .then(|| held(p, &page, view).unwrap_or_else(|| page.follow(beat, view)) * u);
    let mut area = ScrollArea::both()
        .id_salt(("staves", o.first, o.page))
        .auto_shrink([false, false])
        .max_height((height - 34.).max(90.));
    if let Some(x) = glide {
        area = area.horizontal_scroll_offset(snap(x));
    }
    let mut seek = None;
    area.show_viewport(ui, |ui, view| {
        let mut at = HEADER * u;
        let lanes: Vec<Lane> = page
            .rows
            .iter()
            .map(|row| {
                let top = at;
                let base = row
                    .staves
                    .iter()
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
            .collect();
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
        for ((lane, row), (part, t)) in lanes.iter().zip(&page.rows).zip(&tracks) {
            if lane.bottom < view.top() || lane.top > view.bottom() {
                continue;
            }
            let head = r.top() + lane.base[0];
            let foot = r.top() + lane.base[lane.base.len() - 1];
            let top = head - row.staves[0].height() * u;
            for (staff, base) in row.staves.iter().zip(&lane.base) {
                let y = r.top() + base;
                let (n, gap) = staff.lines();
                for j in 0..n {
                    let y = y - j as f32 * gap * u;
                    let color = soft.gamma_multiply(0.64);
                    let end = on(page.bars[page.bars.len() - 1].right).min(viewport.right());
                    score.line(pos2(edge, y), pos2(end, y), 0.09, color);
                    fixed.line(pos2(viewport.left() + names, y), pos2(edge, y), 0.09, color);
                }
                for i in seen.clone() {
                    let b = &page.bars[i];
                    let after = page.bars.get(i + 1);
                    let ends = Ends {
                        len: b.len,
                        next: on(after.map_or(b.right, |n| n.start())),
                        middle: on((b.start() - 0.75 + b.right) / 2.),
                    };
                    score.bar(staff, staff.marks(i), &|tick| on(b.at(tick)), ends, y);
                    if b.change && staff.strings == 0 {
                        let (now, was) = (row.fifths[i], row.fifths[i - 1]);
                        if now != was {
                            let cancel = now == 0;
                            let f = if cancel { was } else { now };
                            score.key(staff.clef, f, cancel, on(b.left + 1.1), y);
                        }
                        if b.sig != page.bars[i - 1].sig {
                            let after = now.abs().max(was.abs()) as f32;
                            score.digits(b.sig, on(b.left + after + 2.), y);
                        }
                    }
                }
            }
            for b in &page.bars[seen.clone()] {
                let x = on(b.right);
                score.line(pos2(x, top), pos2(x, foot), 0.13, ink);
            }
            signature(
                &fixed,
                row,
                &page,
                from,
                part,
                viewport.left() + names,
                |i| r.top() + lane.base[i],
            );
            let x = viewport.left() + names;
            let width = if row.staves.len() > 1 { 0.3 } else { 0.13 };
            fixed.line(pos2(x, top), pos2(x, foot), width, ink);
            let middle = (top + foot) / 2.;
            let labels = painter.with_clip_rect(
                painter
                    .clip_rect()
                    .intersect(painter.clip_rect().with_max_x(x - u * 0.5)),
            );
            let tuning = row.tuning.map(|t| format!("{} · {t}", part.instrument));
            for (dy, name, size, color) in [
                (-0.95, t.name.as_str(), 1.4, ink),
                (
                    0.95,
                    tuning.as_deref().unwrap_or(&part.instrument),
                    1.15,
                    soft,
                ),
            ] {
                let g = labels.layout_no_wrap(name.into(), FontId::proportional(size * u), color);
                // Long names keep their start.
                let x = (x - u - g.size().x).max(viewport.left() + 14.);
                labels.galley(pos2(x, middle + dy * u - g.size().y / 2.), g, color);
            }
        }
        let mut busy = f32::NEG_INFINITY;
        for b in &page.bars[from.saturating_sub(8)..to] {
            let x = on(b.left) + 0.6 * u;
            let a = p.meter.bar_start(b.number);
            let end = p.meter.bar_end(b.number);
            let marker = p
                .cues
                .iter()
                .find(|c| o.markers && !c.lyric && (a..end).contains(&c.start));
            // A long section name covers the next bar numbers, never the reverse.
            if x < busy && marker.is_none() {
                continue;
            }
            let text = marker.map_or_else(
                || b.number.to_string(),
                |c| format!("{}   {}", b.number, c.text),
            );
            let g = score.words(&text, 1.35, soft);
            busy = x + g.size().x + u;
            let y = r.top() + u * 1.9 - g.size().y / 2.;
            score.add(epaint::TextShape::new(pos2(x, y), g, soft));
        }
        score.flush();
        fixed.flush();
        if shown {
            // Between whole pixels, so the line itself never trembles.
            let x = match glide {
                Some(x) => {
                    viewport.left() + left + page.at(beat) * u - x.min(size.x - view.width())
                }
                None => on(page.at(beat)),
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
                if o.paper { Color32::DARK_GREEN } else { MINT },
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
    seek
}

/// A loop that fits the view needs no scrolling at all.
fn held(p: &Project, page: &Page, view: f32) -> Option<f32> {
    let (a, b) = (page.at(p.loop_start), page.at(p.loop_end));
    (p.repeat && b > a && b - a < view * 0.86)
        .then(|| (a - (view - (b - a)) / 2.).clamp(0., (page.width - view).max(0.)))
}

/// The clef, key and meter in force at the left edge.
fn signature(
    pen: &Pen,
    row: &Row,
    page: &Page,
    bar: usize,
    part: &Part,
    x: f32,
    y: impl Fn(usize) -> f32,
) {
    let bar = bar.min(page.bars.len() - 1);
    let f = row.fifths[bar];
    for (i, staff) in row.staves.iter().enumerate() {
        pen.clef(staff, part.octaves(), x + 1.9 * pen.u, y(i));
        if staff.strings == 0 {
            pen.key(staff.clef, f, false, x + CLEF * pen.u, y(i));
            let after = CLEF + f.abs() as f32 + 1.1;
            pen.digits(page.bars[bar].sig, x + after * pen.u, y(i));
        }
    }
}
