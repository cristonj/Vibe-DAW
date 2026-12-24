//! Pages for paper: the song broken into lines that fill the width, with a title
//! on top. The window shows them as they print, and a PDF holds the same lines.
use super::{
    layout::{Page, Row, space},
    page::{Lane, Pen, Strip, lanes, signs, titles},
    rhythm::DIV,
    *,
};
use crate::files::pdf::Pdf;
use anyhow::{Context as _, ensure};
use std::sync::Arc;

const MARGIN: f32 = 42.;
/// Staff spaces in points: about 1.55, 1.75 and 2.1 mm.
const SPACES: [f32; 3] = [4.4, 5., 6.];
/// Room between two lines, in staff spaces.
const BETWEEN: f32 = 1.5;
/// How much a line may squeeze its notes together.
const TIGHT: f32 = 0.95;
const PAPER: Color32 = Color32::WHITE;
const INK: Color32 = Color32::BLACK;
const GREY: Color32 = Color32::from_gray(70);
/// Drawn units in a point of a PDF. Letters land on whole units.
const FINE: f32 = 8.;

/// What is written on the page besides the music. It stays with the song.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Words {
    /// Empty for the name of the song.
    pub title: String,
    pub subtitle: String,
    pub composer: String,
    /// At the foot of the first page, such as a copyright line.
    pub footer: String,
}
impl Words {
    const KEY: &'static str = "sheet";
    fn fields(&mut self) -> [(&'static str, &mut String); 4] {
        [
            ("title", &mut self.title),
            ("subtitle", &mut self.subtitle),
            ("composer", &mut self.composer),
            ("footer", &mut self.footer),
        ]
    }
    pub fn of(p: &Project) -> Self {
        let mut words = Self::default();
        if let Some(saved) = p.extensions.as_ref().and_then(|e| e.get(Self::KEY)) {
            for (name, text) in words.fields() {
                if let Some(v) = saved.get(name).and_then(|v| v.as_str()) {
                    *text = v.into();
                }
            }
        }
        words
    }
    pub fn store(mut self, p: &mut Project) {
        let saved: serde_json::Map<String, serde_json::Value> = (self.fields().into_iter())
            .filter(|(_, text)| !text.trim().is_empty())
            .map(|(name, text)| (name.into(), std::mem::take(text).into()))
            .collect();
        if saved.is_empty() {
            let Some(all) = &mut p.extensions else { return };
            Arc::make_mut(all).remove(Self::KEY);
            if all.is_empty() {
                p.extensions = None;
            }
        } else {
            let all = p.extensions.get_or_insert_default();
            Arc::make_mut(all).insert(Self::KEY.into(), saved.into());
        }
    }
    pub fn heading<'a>(&'a self, p: &'a Project) -> &'a str {
        if self.title.trim().is_empty() {
            &p.name
        } else {
            &self.title
        }
    }
}

/// How the pages are set.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Setup {
    pub letter: bool,
    /// Small, medium or large staves.
    pub size: usize,
    /// Every part starts on a page of its own, to hand out.
    pub apart: bool,
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            letter: false,
            size: 1,
            apart: false,
        }
    }
}
impl Setup {
    pub fn paper(&self) -> Vec2 {
        if self.letter {
            vec2(612., 792.)
        } else {
            vec2(595.28, 841.89)
        }
    }
}

/// The parts that share a line.
struct Group {
    /// Places among the parts that are shown.
    parts: Vec<usize>,
    lanes: Vec<Lane>,
    /// Points in a staff space.
    u: f32,
    names: f32,
}
struct Line {
    group: usize,
    page: Page,
    /// The first bar, counted from the first one shown.
    from: usize,
    before: i32,
    /// From the top of the paper.
    top: f32,
    edge: f32,
    right: f32,
    meter: bool,
    finish: bool,
}
pub(super) struct Sheet {
    pub paper: Vec2,
    groups: Vec<Group>,
    lines: Vec<Line>,
    /// The lines of each page.
    pub pages: Vec<std::ops::Range<usize>>,
}

/// What a sheet was laid out from. The parts change as a whole.
#[derive(Clone)]
struct Source {
    page: Arc<Page>,
    setup: Setup,
    words: Words,
    names: Vec<String>,
}
#[derive(Clone, Default)]
struct Kept(Option<(Source, Arc<Sheet>)>);
impl Kept {
    pub fn get(
        &mut self,
        painter: &Painter,
        p: &Project,
        o: &Score,
        words: &Words,
        page: &Arc<Page>,
    ) -> Arc<Sheet> {
        let names: Vec<_> = (o.active(p))
            .map(|(part, t)| format!("{}\n{}", t.name, part.instrument))
            .collect();
        if let Some((was, sheet)) = &self.0
            && Arc::ptr_eq(&was.page, page)
            && was.setup == o.setup
            && was.words == *words
            && was.names == names
        {
            return sheet.clone();
        }
        let sheet = Arc::new(Sheet::new(painter, p, o, words, page));
        let source = Source {
            page: page.clone(),
            setup: o.setup.clone(),
            words: words.clone(),
            names,
        };
        self.0 = Some((source, sheet.clone()));
        sheet
    }
}

/// Where the title block ends, from the top margin.
fn heading(words: &Words) -> f32 {
    let subtitle = if words.subtitle.trim().is_empty() {
        0.
    } else {
        18.
    };
    34. + subtitle + 20.
}

/// Breaks bars into lines that need the least stretching. `width` says how wide
/// bars a to b are, and `room` how much there is from bar a on.
fn breaks(
    n: usize,
    width: impl Fn(usize, usize) -> f32,
    room: impl Fn(usize) -> f32,
) -> Vec<usize> {
    let mut best = vec![(f32::INFINITY, 0); n + 1];
    best[0].0 = 0.;
    for a in 0..n {
        let room = room(a);
        for b in a + 1..=n {
            let stretch = room / width(a, b).max(1e-3);
            if stretch < TIGHT && b > a + 1 {
                break;
            }
            let off = stretch - 1.;
            // The last line may stay short.
            let cost = if b == n && off > 0. {
                0.
            } else {
                off * off * if off < 0. { 20. } else { 1. }
            };
            let total = best[a].0 + cost + 0.05;
            if total < best[b].0 {
                best[b] = (total, a);
            }
        }
    }
    let mut ends = vec![];
    let mut at = n;
    while at > 0 {
        ends.push(at);
        at = best[at].1;
    }
    ends.reverse();
    ends
}

/// The size of a staff space. Staves shrink a little when that puts another line
/// on every page, and as much as it takes for one line to fit.
fn staff(rows: &[Arc<Row>], u: f32, most: f32, long: bool) -> f32 {
    let height = |u: f32| tall(&lanes(rows, u, &|v| v));
    if long {
        for step in 0..=6 {
            let u = u * (1. - 0.05 * step as f32);
            let (line, gap) = (height(u), BETWEEN * u);
            let n = ((most + gap) / (line + gap)).floor();
            if n * (line + gap) - gap > most * 0.72 {
                return u;
            }
        }
    }
    let mut u = u;
    for _ in 0..3 {
        let line = height(u);
        if line > most {
            u *= most / line * 0.995;
        }
    }
    u
}

/// Where a page is drawn and what is on it.
struct Desk<'a> {
    painter: &'a Painter,
    p: &'a Project,
    o: &'a Score,
    words: &'a Words,
    /// The corner of the paper, units in a point and pixels in a unit.
    at: Pos2,
    zoom: f32,
    ppp: f32,
}

impl Sheet {
    fn new(painter: &Painter, p: &Project, o: &Score, words: &Words, page: &Page) -> Self {
        let paper = o.setup.paper();
        let tracks: Vec<_> = o.active(p).collect();
        let (first, last) = (page.bars[0].number, page.bars[page.bars.len() - 1].number);
        let sets: Vec<Vec<usize>> = if o.setup.apart {
            (0..page.rows.len()).map(|i| vec![i]).collect()
        } else {
            vec![(0..page.rows.len()).collect()]
        };
        let mut sheet = Self {
            paper,
            groups: vec![],
            lines: vec![],
            pages: vec![],
        };
        let bottom = paper.y - MARGIN - 14.;
        let head = heading(words);
        for parts in sets {
            let rows: Vec<Arc<Row>> = parts.iter().map(|&i| page.rows[i].clone()).collect();
            let shown: Vec<_> = parts.iter().map(|&i| tracks[i]).collect();
            let most = bottom - MARGIN - head;
            let long = page.width * SPACES[o.setup.size.min(2)] > paper.x - 2. * MARGIN;
            let u = staff(&rows, SPACES[o.setup.size.min(2)], most, long);
            let lanes = lanes(&rows, u, &|v| v);
            let line_height = tall(&lanes);
            let names = if rows.len() > 1 {
                let sizes = [1.4 * u * 8., 1.15 * u * 8.];
                let all = titles(painter, &rows, &shown, sizes, [INK, GREY]);
                let widest = all.iter().flatten().map(|g| g.size().x / 8.);
                widest.fold(0., f32::max).min(paper.x * 0.2) + 1.4 * u
            } else {
                0.
            };
            let whole = space(p, first, last, false, rows.clone());
            let bars = &whole.bars;
            let meter = |a: usize| a == 0 || bars[a].sig != bars[a - 1].sig;
            let sign = |a: usize| signs(&rows, a..a + 1) + if meter(a) { 3.2 } else { 0.9 };
            let full = (paper.x - 2. * MARGIN - names) / u;
            // The signature at the start of a line stands for a change in its first bar.
            let start = |a: usize| bars[a].left + bars[a].signs;
            let ends = breaks(
                bars.len(),
                |a, b| bars[b - 1].right - start(a),
                |a| full - sign(a),
            );
            let group = sheet.groups.len();
            let mut from = 0;
            let mut y = MARGIN + head;
            let mut opened = sheet.lines.len();
            for end in ends {
                if y + line_height > bottom && sheet.lines.len() > opened {
                    sheet.close(opened, line_height, bottom);
                    opened = sheet.lines.len();
                    y = MARGIN + 6.;
                }
                let natural = bars[end - 1].right - start(from);
                let room = full - sign(from);
                let ends_here = end == bars.len();
                let by = (room / natural).min(if ends_here { 1.2 } else { f32::INFINITY });
                let edge = MARGIN + names + sign(from) * u;
                sheet.lines.push(Line {
                    group,
                    page: Page {
                        bars: (bars[from..end].iter())
                            .map(|b| b.stretched(start(from), by))
                            .collect(),
                        rows: rows.clone(),
                        width: natural * by,
                    },
                    from,
                    before: if from > 0 { bars[from - 1].len } else { 0 },
                    top: y,
                    edge,
                    right: edge + natural * by * u,
                    meter: meter(from),
                    finish: ends_here,
                });
                y += line_height + BETWEEN * u;
                from = end;
            }
            sheet.close(opened, line_height, bottom);
            sheet.groups.push(Group {
                parts,
                lanes,
                u,
                names,
            });
        }
        sheet
    }
    /// Ends a page, and spreads its lines when they nearly fill it.
    fn close(&mut self, from: usize, tall: f32, bottom: f32) {
        let to = self.lines.len();
        if to == from {
            return;
        }
        let left = bottom - self.lines[to - 1].top - tall;
        let gaps = (to - from - 1) as f32;
        if gaps > 0. && left < tall {
            for (i, line) in self.lines[from..to].iter_mut().enumerate() {
                line.top += left * i as f32 / gaps;
            }
        }
        self.pages.push(from..to);
    }
    /// The shapes of one page.
    fn shapes(&self, desk: &Desk, n: usize) -> Vec<Shape> {
        let &Desk {
            painter,
            p,
            o,
            at,
            zoom,
            ppp,
            ..
        } = desk;
        let tracks: Vec<_> = o.active(p).collect();
        let lines = &self.lines[self.pages[n].clone()];
        let mut out = vec![];
        self.head(desk, &tracks, n, &mut out);
        for line in lines {
            let group = &self.groups[line.group];
            let u = group.u * zoom;
            let pen = Pen {
                p: painter,
                ink: INK,
                soft: GREY,
                paper: PAPER,
                u,
                ppp,
                plain: true,
                shapes: Default::default(),
                glyphs: Default::default(),
            };
            let shown: Vec<_> = group.parts.iter().map(|&i| tracks[i]).collect();
            let names = if group.names > 0. {
                titles(
                    painter,
                    &line.page.rows,
                    &shown,
                    [1.4 * u, 1.15 * u],
                    [INK, GREY],
                )
            } else {
                vec![vec![]; shown.len()]
            };
            let x = |v: f32| at.x + v * zoom;
            let top = at.y + line.top * zoom;
            // The lanes were measured in points.
            let lanes: Vec<_> = group.lanes.iter().map(|l| l.scaled(zoom)).collect();
            Strip {
                page: &line.page,
                skip: line.from,
                before: line.before,
                lanes: &lanes,
                tracks: &shown,
                titles: &names,
                seen: 0..line.page.bars.len(),
                top,
                left: x(MARGIN),
                staff: x(MARGIN + group.names),
                edge: x(line.edge),
                right: x(line.right),
                origin: x(line.edge),
                visible: Rangef::EVERYTHING,
                printed: true,
                meter: line.meter,
                finish: line.finish,
            }
            .draw(&pen, &pen, &pen, p);
            self.labels(&pen, p, o, line, at.x, top);
            out.append(&mut pen.shapes.take());
        }
        out
    }
    /// Bar numbers at the start of each line, sections and the tempo. `left` is
    /// the edge of the paper.
    fn labels(&self, pen: &Pen, p: &Project, o: &Score, line: &Line, left: f32, top: f32) {
        let (u, group) = (pen.u, &self.groups[line.group]);
        let zoom = u / group.u;
        let edge = left + line.edge * zoom;
        let staff = top + group.lanes[0].first() * zoom;
        let height = line.page.rows[0].staves[0].height() * u;
        if line.from > 0 {
            let number = line.page.bars[0].number.to_string();
            let g = pen.words(&number, 1.25, GREY);
            let x = left + (MARGIN + group.names) * zoom;
            let y = staff - height - 1.7 * u - g.size().y;
            pen.add(epaint::TextShape::new(pos2(x, y), g, GREY));
        }
        let y = top + 1.6 * u;
        let clock = p.clock();
        let speed = |b: &layout::Bar| clock.bpm_at(f64::from(b.beat));
        let mut before = (line.from > 0)
            .then(|| p.meter.bar_start(line.page.bars[0].number - 1))
            .map(|beat| clock.bpm_at(f64::from(beat)));
        // Where the row is free again.
        let mut free = f32::NEG_INFINITY;
        for b in &line.page.bars {
            let mut x = free.max(edge + b.start() * u - 0.6 * u);
            let bpm = speed(b);
            if before.replace(bpm) != Some(bpm) {
                x = tempo(pen, pos2(x, y), bpm as f32) + 1.8 * u;
                free = x;
            }
            let end = p.meter.bar_end(b.number);
            let section =
                (p.cues.iter()).find(|c| o.markers && !c.lyric && (b.beat..end).contains(&c.start));
            if let Some(c) = section {
                let font = bold(1.5 * u);
                let g = pen.p.layout_no_wrap(c.text.clone(), font, INK);
                let size = g.size();
                pen.add(epaint::TextShape::new(pos2(x, y - size.y / 2.), g, INK));
                free = x + size.x + u;
            }
        }
    }
    /// The title block on the first page of each group, and the foot of each page.
    fn head(&self, desk: &Desk, tracks: &[(&Part, &Track)], n: usize, out: &mut Vec<Shape>) {
        let &Desk {
            painter,
            p,
            words,
            at,
            zoom,
            ..
        } = desk;
        let first = &self.lines[self.pages[n].start];
        let group = &self.groups[first.group];
        let mut put = |text: &str, font: FontId, y: f32, align: Align, color: Color32| {
            if text.trim().is_empty() {
                return;
            }
            let font = FontId::new(font.size * zoom, font.family);
            let mut job = text::LayoutJob::simple_singleline(text.trim().into(), font, color);
            let room = (self.paper.x - 2. * MARGIN) * zoom;
            job.wrap = text::TextWrapping::truncate_at_width(room);
            let g = painter.layout_job(job);
            let x = match align {
                Align::Min => MARGIN * zoom,
                Align::Center => (self.paper.x * zoom - g.size().x) / 2.,
                Align::Max => (self.paper.x - MARGIN) * zoom - g.size().x,
            };
            let pos = at + vec2(x, y * zoom);
            out.push(epaint::TextShape::new(pos, g, color).into());
        };
        let title = words.heading(p);
        let part = (group.parts.len() == 1).then(|| tracks[group.parts[0]]);
        let part = part.map(|(part, t)| {
            if part.instrument.is_empty() || part.instrument == t.name {
                t.name.clone()
            } else {
                format!("{}  ·  {}", t.name, part.instrument)
            }
        });
        if first.from == 0 {
            let mut y = MARGIN - 8.;
            put(title, bold(23.), y, Align::Center, INK);
            y += 32.;
            if !words.subtitle.trim().is_empty() {
                put(
                    &words.subtitle,
                    FontId::proportional(12.5),
                    y,
                    Align::Center,
                    GREY,
                );
                y += 18.;
            }
            put(
                &words.composer,
                FontId::proportional(11.),
                y,
                Align::Max,
                INK,
            );
            put(part.as_deref().unwrap_or(""), bold(11.), y, Align::Min, INK);
            put(
                &words.footer,
                FontId::proportional(8.5),
                self.paper.y - MARGIN + 2.,
                Align::Min,
                GREY,
            );
        }
        let foot = if first.from == 0 {
            (n + 1).to_string()
        } else {
            let part = part.map_or(String::new(), |t| format!("  ·  {t}"));
            format!("{title}{part}  ·  {}", n + 1)
        };
        if self.pages.len() > 1 {
            let y = self.paper.y - MARGIN + 2.;
            put(&foot, FontId::proportional(8.5), y, Align::Max, GREY);
        }
    }
    /// The line that plays at a beat, given the part of the song on it.
    fn playing(&self, beat: f32) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(move |l| {
            let (a, b) = (&l.page.bars[0], &l.page.bars[l.page.bars.len() - 1]);
            (a.beat..b.beat + b.len as f32 / DIV as f32).contains(&beat)
        })
    }
    fn page_of(&self, line: &Line) -> usize {
        let i = (self.lines.iter())
            .position(|l| std::ptr::eq(l, line))
            .unwrap_or(0);
        self.pages.partition_point(|r| r.end <= i)
    }
}
fn tall(lanes: &[Lane]) -> f32 {
    lanes.last().map_or(0., |l| l.bottom)
}
/// A quarter note and the beats in a minute. Returns where it ends.
fn tempo(pen: &Pen, at: Pos2, bpm: f32) -> f32 {
    let u = pen.u;
    let head = pen.p.layout_no_wrap(
        '\u{e0a4}'.into(),
        FontId::new(2.6 * u, FontFamily::Name("notation".into())),
        INK,
    );
    let wide = head.mesh_bounds.width();
    let y = at.y + 0.55 * u;
    pen.center(head, at.x + wide / 2., y);
    let stem = at.x + wide - 0.05 * u;
    pen.line(pos2(stem, y - 0.1 * u), pos2(stem, y - 2.1 * u), 0.09, INK);
    let text = format!("= {}", (bpm * 10.).round() / 10.);
    let g = pen.words(&text, 1.35, INK);
    let origin = crate::skin::ink_origin(&g, pos2(at.x + wide + 0.6 * u, at.y), Align::Min);
    let end = origin.x + g.size().x;
    pen.add(epaint::TextShape::new(origin, g, INK));
    end
}

/// Writes the pages as they are shown.
pub(in crate::studio) fn save_pdf(path: &Path, p: &Project, o: &Score) -> Result<()> {
    let mut o = o.clone();
    o.listen(p, true);
    ensure!(o.active(p).next().is_some(), "Choose a track with notes.");
    let page = loop {
        if let Some(page) = layout::page(p, &o, o.first, o.last)
            && !o.engraving.busy()
        {
            break page;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let words = Words::of(p);
    let ctx = Context::default();
    let fonts = crate::skin::fonts();
    ctx.set_fonts(fonts.clone());
    let mut made = None;
    // Text can be measured inside a frame only.
    let _ = ctx.run(RawInput::default(), |ctx| {
        let painter = Painter::new(ctx.clone(), LayerId::background(), Rect::EVERYTHING);
        let sheet = Sheet::new(&painter, p, &o, &words, &page);
        let mut pdf = Pdf::new(
            words.heading(p),
            &words.composer,
            sheet.paper.into(),
            FINE,
            fonts.clone(),
        );
        let desk = Desk {
            painter: &painter,
            p,
            o: &o,
            words: &words,
            at: Pos2::ZERO,
            zoom: FINE,
            ppp: 1.,
        };
        let done = (0..sheet.pages.len()).try_for_each(|n| pdf.page(sheet.shapes(&desk, n)));
        made = Some(done.map(|()| pdf));
    });
    let pdf = made.context("No page was made")??;
    files::atomic(path, |file| {
        let mut out = std::io::BufWriter::new(file);
        pdf.write(&mut out)?;
        std::io::Write::flush(&mut out)?;
        Ok(())
    })
}

/// The pages in the window, one below the other. Returns the beat that was clicked.
pub(super) fn show(
    ui: &mut Ui,
    p: &Project,
    o: &Score,
    words: &Words,
    beat: f32,
    playing: bool,
) -> Option<f32> {
    let Some(page) = layout::page(p, o, o.first, o.last) else {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
        ui.centered_and_justified(|ui| label(ui, "Laying out the page…"));
        return None;
    };
    let id = ui.id().with("printed");
    let mut kept: Kept = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let sheet = kept.get(ui.painter(), p, o, words, &page);
    ui.data_mut(|d| d.insert_temp(id, kept));
    let ppp = ui.ctx().pixels_per_point();
    // At 100% a page is as wide as on paper, on a screen of 96 dots an inch.
    let zoom = o.scale / 0.75;
    let size = sheet.paper * zoom;
    let gap = 16.;
    let mut seek = None;
    ScrollArea::both()
        .id_salt("paper")
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, view| {
            let wide = size.x.max(ui.available_width() - 12.);
            let count = sheet.pages.len();
            let long = count as f32 * (size.y + gap) + gap;
            let (r, hit) = ui.allocate_exact_size(vec2(wide, long), Sense::click());
            let round = |v: f32| (v * ppp).round() / ppp;
            let corner = |n: usize| {
                pos2(
                    round(r.left() + (wide - size.x) / 2.),
                    round(r.top() + gap + n as f32 * (size.y + gap)),
                )
            };
            let seen = view.translate(r.min.to_vec2());
            let painter = ui.painter_at(seen.intersect(ui.clip_rect()));
            for n in 0..count {
                let paper = Rect::from_min_size(corner(n), size);
                if !paper.intersects(seen) {
                    continue;
                }
                painter.rect_filled(paper, 2., PAPER);
                let desk = Desk {
                    painter: &painter,
                    p,
                    o,
                    words,
                    at: paper.min,
                    zoom,
                    ppp,
                };
                painter.extend(sheet.shapes(&desk, n));
            }
            let place = |line: &Line| {
                let at = corner(sheet.page_of(line));
                let top = at.y + line.top * zoom;
                let bottom = top + tall(&sheet.groups[line.group].lanes) * zoom;
                let (left, right) = (at.x + line.edge * zoom, at.x + line.right * zoom);
                Rect::from_min_max(pos2(left, top), pos2(right, bottom))
            };
            for (i, line) in sheet.playing(beat).enumerate() {
                let r = place(line);
                let u = sheet.groups[line.group].u * zoom;
                let x = r.left() + line.page.marker(beat) * u;
                let y = Rangef::new(r.top() + 3. * u, r.bottom());
                painter.vline(x, y, Stroke::new(1.6_f32, INK));
                let key = id.with("followed");
                let last: Option<f32> = ui.data(|d| d.get_temp(key));
                if i == 0 && last != Some(r.top() - corner(0).y) {
                    ui.data_mut(|d| d.insert_temp(key, r.top() - corner(0).y));
                    if playing && o.follow && !seen.contains_rect(r.with_max_x(r.left())) {
                        ui.scroll_to_rect(r.expand(8.), Some(Align::Center));
                    }
                }
            }
            if hit.clicked()
                && let Some(pos) = hit.interact_pointer_pos()
                && let Some(line) = sheet.lines.iter().find(|l| place(l).contains(pos))
            {
                let u = sheet.groups[line.group].u * zoom;
                seek = Some(line.page.beat((pos.x - place(line).left()) / u));
            }
        });
    seek
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long() -> Project {
        let mut p = Project::demo();
        for t in &mut p.tracks {
            let clips = t.clips.clone();
            for i in 1..6 {
                t.clips.extend(clips.iter().cloned().map(|mut c| {
                    c.start += 32. * i as f32;
                    c
                }));
            }
        }
        p.set_meter(9, Some(Signature::new(3, 4))).unwrap();
        p
    }
    fn sheet(p: &Project, o: &Score, words: &Words) -> Sheet {
        let ctx = Context::default();
        ctx.set_fonts(crate::skin::fonts());
        let page = layout::page(p, o, o.first, o.last).unwrap();
        let mut made = None;
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), Rect::EVERYTHING);
            made = Some(Sheet::new(&painter, p, o, words, &page));
        });
        made.unwrap()
    }

    #[test]
    fn pages_hold_every_bar_once_inside_the_margins() {
        let p = long();
        let mut o = Score::new(&p);
        o.sync(&p);
        for (letter, size, apart) in [(false, 1, false), (true, 0, true), (false, 2, false)] {
            o.setup = Setup {
                letter,
                size,
                apart,
            };
            let s = sheet(&p, &o, &Words::default());
            let paper = o.setup.paper();
            assert_eq!(s.groups.len(), if apart { p.tracks.len() } else { 1 });
            for (g, group) in s.groups.iter().enumerate() {
                let lines = || s.lines.iter().filter(|l| l.group == g);
                let bars: Vec<_> = lines()
                    .flat_map(|l| l.page.bars.iter().map(|b| b.number))
                    .collect();
                assert_eq!(bars, (o.first..=o.last).collect::<Vec<_>>());
                for line in lines() {
                    assert!(line.right <= paper.x - MARGIN + 0.5, "{}", line.right);
                    let last = &line.page.bars[line.page.bars.len() - 1];
                    let width = line.edge + last.right * group.u;
                    assert!((width - line.right).abs() < 0.5);
                    assert!(line.top + tall(&group.lanes) <= paper.y - MARGIN);
                }
            }
            // Pages follow each other without gaps.
            let mut next = 0;
            for page in &s.pages {
                assert_eq!(page.start, next);
                next = page.end;
            }
            assert_eq!(next, s.lines.len());
        }
    }
    #[test]
    fn titles_stay_with_the_song_and_leave_nothing_behind() {
        let mut p = Project::demo();
        let words = Words {
            title: "Afterglow (live)".into(),
            composer: "Ana Díaz".into(),
            ..Default::default()
        };
        words.clone().store(&mut p);
        let text = serde_json::to_string(&p).unwrap();
        let p: Project = serde_json::from_str(&text).unwrap();
        assert!(Words::of(&p) == words && words.heading(&p) == "Afterglow (live)");
        let mut p = p;
        Words::default().store(&mut p);
        assert!(p.extensions.is_none());
        assert_eq!(Words::default().heading(&p), p.name);
    }
    #[test]
    fn a_pdf_has_every_page_and_word() {
        let mut p = long();
        Words {
            subtitle: "For five players".into(),
            composer: "Ana Díaz".into(),
            footer: "© 2026".into(),
            ..Default::default()
        }
        .store(&mut p);
        let folder = std::env::temp_dir().join(format!("vibe-sheet-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut o = Score::new(&p);
        o.sync(&p);
        for (name, apart, chords) in [("score", false, false), ("parts", true, true)] {
            (o.setup.apart, o.chords) = (apart, chords);
            let path = folder.join(format!("{name}.pdf"));
            save_pdf(&path, &p, &o).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(b"%PDF-") && bytes.ends_with(b"%%EOF\n"));
            let pages = sheet(&p, &o, &Words::of(&p)).pages.len();
            assert!(String::from_utf8_lossy(&bytes).contains(&format!("/Count {pages}/")));
        }
        if std::env::var_os("VIBE_KEEP").is_none() {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}
