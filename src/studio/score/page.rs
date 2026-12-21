//! Aligned, continuous score. Only engrave measures inside the viewport.
use super::*;

struct Pen<'a> {
    p: &'a Painter,
    ink: Color32,
    soft: Color32,
    u: f32,
}
impl Pen<'_> {
    fn symbol(&self, ch: char, x: f32, y: f32) {
        centered_text(
            self.p,
            pos2(x, y),
            &ch.to_string(),
            FontId::new(4. * self.u, FontFamily::Name("notation".into())),
            self.ink,
        );
    }
    fn stroke(&self, a: Pos2, b: Pos2) {
        self.p
            .line_segment([a, b], Stroke::new((self.u * 0.125).max(1.), self.ink));
    }
    fn clef(&self, part: &Part, x: f32, y: f32) {
        let (_, sign, line, _) = part.clef.info();
        let (ch, adjust) = match sign {
            "G" => ('\u{e050}', -0.875),
            "F" => ('\u{e062}', 0.746),
            "C" => ('\u{e05c}', 0.),
            _ => ('\u{e069}', 0.),
        };
        self.symbol(ch, x, y + (1. - line as f32 + adjust) * self.u);
    }
    fn key(&self, part: &Part, f: i32, x: f32, y: f32) {
        let bottom = part.clef.info().3;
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
            self.symbol(
                if f > 0 { '\u{e262}' } else { '\u{e260}' },
                x + i as f32 * self.u,
                y - (h as f32 * 0.5 + if f < 0 { 0.52 } else { 0. }) * self.u,
            );
        }
    }
    fn bar(&self, part: &Part, slices: &[Slice], bar: &Bar, o: &Score, y: f32, bottom_pad: f32) {
        let u = self.u;
        let bottom = part.clef.info().3;
        let drums = part.clef == Clef::Percussion;
        let f = if drums {
            0
        } else {
            fifths(bar.key, part.shift(o.concert))
        };
        if bar.signature {
            self.clef(part, bar.left + 2. * u, y);
            self.key(part, f, bar.left + 4. * u, y);
            for (i, n) in [bar.sig.numerator, bar.sig.denominator].iter().enumerate() {
                let digits = n.to_string();
                for (j, ch) in digits.bytes().enumerate() {
                    self.symbol(
                        char::from_u32(0xe080 + u32::from(ch - b'0')).unwrap(),
                        bar.start - 2.6 * u
                            + (j as f32 - (digits.len() - 1) as f32 / 2.) * 1.36 * u,
                        y + (-3. + i as f32 * 2.) * u,
                    );
                }
            }
        }
        let mut alterations = std::collections::HashMap::new();
        let group = if bar.sig.denominator == 8
            && bar.sig.numerator.is_multiple_of(3)
            && bar.sig.numerator >= 6
        {
            12
        } else {
            DIV
        };
        let mut beam = None;
        for (index, slice) in slices.iter().enumerate() {
            // Beam equal consecutive subdivisions within each simple or compound beat.
            if slice.duration < 8 && !slice.notes.is_empty() && beam.is_none() {
                let run = &slices[index..];
                let count = run
                    .iter()
                    .take_while(|s| {
                        s.at / group == slice.at / group
                            && s.duration == slice.duration
                            && !s.notes.is_empty()
                    })
                    .count();
                if count >= 2 {
                    let (lo, hi) = run[..count]
                        .iter()
                        .flat_map(|s| &s.notes)
                        .map(|n| Pitch::new(n.midi, part, o.concert, f).index - bottom)
                        .fold((i32::MAX, i32::MIN), |(l, h), v| (l.min(v), h.max(v)));
                    let down = lo + hi >= 8;
                    let dir = if down { 1. } else { -1. };
                    let tip = y - u * 0.5 * (if down { lo } else { hi }) as f32 + dir * 3.45 * u;
                    let x1 = bar.at(slice.at as f32) - dir * 0.54 * u;
                    let x2 = bar.at(run[count - 1].at as f32) - dir * 0.54 * u;
                    for level in 0..if slice.duration >= 4 {
                        1
                    } else if slice.duration >= 2 {
                        2
                    } else {
                        3
                    } {
                        let py = tip - dir * (level as f32 * 0.73 + 0.18) * u;
                        self.p.line_segment(
                            [pos2(x1, py), pos2(x2, py)],
                            Stroke::new(0.44 * u, self.ink),
                        );
                    }
                    beam = Some((down, tip, index + count - 1));
                }
            }
            let beamed = beam;
            if beam.is_some_and(|(_, _, last)| last == index) {
                beam = None
            }
            let x = bar.at(slice.at as f32);
            let (kind, dotted) = value(slice.duration);
            if slice.notes.is_empty() {
                let empty = slices.len() == 1;
                let ch = if empty {
                    '\u{e4e3}'
                } else {
                    match kind {
                        "whole" => '\u{e4e3}',
                        "half" => '\u{e4e4}',
                        "quarter" => '\u{e4e5}',
                        "eighth" => '\u{e4e6}',
                        "16th" => '\u{e4e7}',
                        _ => '\u{e4e8}',
                    }
                };
                let x = if empty {
                    (bar.start + bar.right) * 0.5
                } else {
                    x
                };
                self.symbol(
                    ch,
                    x,
                    y - u * match ch {
                        '\u{e4e3}' => 2.75,
                        '\u{e4e4}' => 2.25,
                        _ => 2.,
                    },
                );
                if dotted && !empty {
                    self.p
                        .circle_filled(pos2(x + u, y - 2.5 * u), 0.16 * u, self.ink);
                }
                continue;
            }
            let pitches: Vec<_> = slice
                .notes
                .iter()
                .map(|n| Pitch::new(n.midi, part, o.concert, f))
                .collect();
            let heights: Vec<_> = pitches.iter().map(|p| p.index - bottom).collect();
            let low = *heights.iter().min().unwrap();
            let high = *heights.iter().max().unwrap();
            let down = beamed.map_or(low + high >= 8, |b| b.0);
            let line_y = |h: i32| y - h as f32 * 0.5 * u;
            for h in ((low..=-2).chain(10..=high)).filter(|h| h % 2 == 0) {
                self.stroke(pos2(x - u, line_y(h)), pos2(x + u, line_y(h)));
            }
            let hints = if o.fingers {
                fingers(part, &slice.notes)
            } else {
                vec![]
            };
            let mut labels = vec![];
            let mut prev = None;
            let mut accidentals = 0;
            for (i, (&pitch, &h)) in pitches.iter().zip(&heights).enumerate() {
                let cy = line_y(h);
                let shifted = prev == Some(h - 1);
                prev = if shifted { None } else { Some(h) };
                let cx = x + if shifted {
                    if down { -u } else { u }
                } else {
                    0.
                };
                let note = &slice.notes[i];
                let tied = note.start < slice.at && (slice.at != 0 || bar.number > o.first);
                let prior = alterations
                    .entry(pitch.index)
                    .or_insert_with(|| key_alter(pitch.index, f));
                if !tied && *prior != pitch.alter {
                    let ch = match pitch.alter {
                        -1 => '\u{e260}',
                        1 => '\u{e262}',
                        _ => '\u{e261}',
                    };
                    self.symbol(
                        ch,
                        cx - (1.25 + accidentals as f32 * 0.87) * u,
                        cy - if pitch.alter < 0 { 0.52 * u } else { 0. },
                    );
                    accidentals += 1;
                }
                *prior = pitch.alter;
                let head = if drums && matches!(pitch.midi, 42 | 46 | 49 | 51 | 57) {
                    '\u{e0a9}'
                } else {
                    match kind {
                        "whole" => '\u{e0a2}',
                        "half" => '\u{e0a3}',
                        _ => '\u{e0a4}',
                    }
                };
                self.symbol(head, cx, cy);
                if dotted {
                    self.p.circle_filled(
                        pos2(cx + u, cy - if h % 2 == 0 { 0.5 * u } else { 0. }),
                        0.16 * u,
                        self.ink,
                    );
                }
                let next = slice.at + slice.duration;
                if note.end > next && (next < bar.len || bar.number < o.last) {
                    let right = if next >= bar.len {
                        bar.right - 0.35 * u
                    } else {
                        bar.at(next as f32) - 0.65 * u
                    };
                    let a = pos2(cx + 0.48 * u, cy + 0.46 * u);
                    let b = pos2(right, a.y);
                    if b.x > a.x {
                        self.p.add(epaint::QuadraticBezierShape::from_points_stroke(
                            [a, a.lerp(b, 0.5) + vec2(0., u), b],
                            false,
                            Color32::TRANSPARENT,
                            Stroke::new(1.2_f32, self.ink),
                        ));
                    }
                }
                if !tied {
                    let mut hint = if o.names {
                        if drums {
                            crate::model::DRUMS
                                .iter()
                                .find(|(m, _)| *m == pitch.midi)
                                .map_or_else(
                                    || pitch.midi.to_string(),
                                    |(_, name)| name.to_string(),
                                )
                        } else {
                            pitch.label()
                        }
                    } else {
                        String::new()
                    };
                    if let Some(f) = hints.get(i).filter(|f| !f.is_empty()) {
                        hint.push(' ');
                        hint.push_str(f);
                    }
                    if !hint.is_empty() {
                        labels.push(hint);
                    }
                }
            }
            if kind != "whole" {
                let dir = if down { 1. } else { -1. };
                let sx = x - dir * 0.54 * u;
                let tip = beamed.map_or_else(
                    || line_y(if down { low } else { high }) + dir * 3.45 * u,
                    |b| b.1,
                );
                self.stroke(
                    pos2(sx, line_y(if down { high } else { low })),
                    pos2(sx, tip),
                );
                if slice.duration < 8 && beamed.is_none() {
                    let flag = if slice.duration >= 4 {
                        0xe240
                    } else if slice.duration >= 2 {
                        0xe242
                    } else {
                        0xe244
                    };
                    self.symbol(
                        char::from_u32(flag + u32::from(down)).unwrap(),
                        sx + 0.52 * u,
                        tip - dir * 1.6 * u,
                    );
                }
            }
            for (i, label_) in labels.iter().rev().enumerate() {
                text(
                    self.p,
                    pos2(x, y + u * (bottom_pad + i as f32 * 1.35)),
                    Align2::CENTER_CENTER,
                    label_,
                    u * 1.15,
                    self.soft,
                );
            }
        }
    }
}
struct Bar<'a> {
    number: u32,
    signature: bool,
    left: f32,
    start: f32,
    right: f32,
    len: i32,
    key: &'a str,
    sig: Signature,
}
impl Bar<'_> {
    fn at(&self, tick: f32) -> f32 {
        self.start + (self.right - self.start) * tick / self.len as f32
    }
}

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
    let u = 10. * o.scale;
    let tracks: Vec<_> = o.active(p).collect();
    let clock = p.clock();
    let height = ui.available_height();
    let width = ui.available_width();
    let mut seek = None;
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
                clock.bpm_at(beat as f64).round(),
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
    let left = (12. * u).min(width * 0.28);
    let bar_width = |n: u32, signature: bool| {
        let a = p.meter.bar_start(n);
        let sig = p.meter.signature_at(a);
        let grid = DIV as f32 / o.grid as f32;
        let f = tracks
            .iter()
            .map(|(part, _)| fifths(p.key_at(a), part.shift(o.concert)).abs())
            .max()
            .unwrap_or(0);
        let pad = if signature {
            (8.5 + f as f32) * u
        } else {
            2. * u
        };
        (
            pad,
            pad + u
                * (sig.length() * grid * if o.names || o.fingers { 3.6 } else { 1.95 }).max(12.),
        )
    };
    let mut area = ScrollArea::both()
        .id_salt(("staves", o.first, o.page))
        .auto_shrink([false, false])
        .max_height((height - 34.).max(90.));
    let current = p.meter.bar_at(beat);
    let start_of = |n: u32| p.meter.bar_start(n);
    let mut bars = Vec::new();
    let mut x = left;
    // Bound geometry even in projects with a very distant last clip.
    let chunk = PAGE_BARS;
    let first = if playing && o.follow && current >= o.first && current <= o.last {
        o.first + (current - o.first) / chunk * chunk
    } else {
        o.first + o.page * chunk
    };
    let last = o.last.min(first + chunk - 1);
    for n in first..=last {
        let signature = n == first
            || (n - first).is_multiple_of(4)
            || p.meter.signature_at(start_of(n)) != p.meter.signature_at(start_of(n - 1))
            || p.key_at(start_of(n)) != p.key_at(start_of(n - 1));
        let (pad, w) = bar_width(n, signature);
        let a = start_of(n);
        let sig = p.meter.signature_at(a);
        bars.push(Bar {
            number: n,
            signature,
            left: x,
            start: x + pad,
            right: x + w,
            len: (sig.length() * DIV as f32) as i32,
            key: p.key_at(a),
            sig,
        });
        x += w;
    }
    if playing
        && o.follow
        && let Some(b) = bars.iter().find(|b| b.number == current)
    {
        area = area.horizontal_scroll_offset(
            (b.at((beat - start_of(current)) * DIV as f32) - width * 0.42)
                .clamp(0., (x - width).max(0.)),
        );
    }
    area.show_viewport(ui, |ui, view| {
        // Reserve ledger lines and annotations independently per part. Even a
        // low piano voicing in treble clef must fit completely above the next staff.
        let mut height = 3.5 * u;
        let mut lanes = Vec::with_capacity(tracks.len());
        for (part, t) in &tracks {
            let (lo, hi) = t
                .clips
                .iter()
                .flat_map(|c| c.notes.iter())
                .fold((127u8, 0u8), |(lo, hi), n| {
                    (lo.min(n.pitch), hi.max(n.pitch))
                });
            let relative =
                |m| (Pitch::new(m, part, o.concert, 0).index - part.clef.info().3) as f32 * 0.5;
            let (top, bottom) = if part.clef == Clef::Percussion {
                (8.5, 5.5)
            } else {
                (
                    (relative(hi) + 2.6).max(8.5),
                    (-relative(lo) + 2.4).max(5.5),
                )
            };
            let y = height + top * u;
            let extra = if o.names || o.fingers { 7. * u } else { 0. };
            let next = y + bottom * u + extra;
            lanes.push((height, y, next, bottom));
            height = next;
        }
        let (r, hit) = ui.allocate_exact_size(vec2(x + u + 10., height), Sense::click());
        let viewport = view.translate(r.min.to_vec2());
        let bounds = inner.intersect(viewport.shrink2(vec2(4., 2.)));
        let painter = ui.painter_at(r.intersect(bounds));
        let edge = viewport.left() + left;
        let clip = painter.clip_rect().intersect(r.with_min_x(edge));
        let page = painter.with_clip_rect(clip);
        let pen = Pen {
            p: &page,
            ink,
            soft,
            u,
        };
        for (i, (part, t)) in tracks.iter().enumerate() {
            let (top, base, end_y, bottom) = lanes[i];
            let y = r.top() + base;
            if i != 0 && (end_y < view.top() || top > view.bottom()) {
                continue;
            }
            let labels = painter.with_clip_rect(
                painter
                    .clip_rect()
                    .intersect(painter.clip_rect().with_max_x(edge - u)),
            );
            text(
                &labels,
                pos2(edge - u, y - 3. * u),
                Align2::RIGHT_CENTER,
                &t.name,
                1.4 * u,
                ink,
            );
            text(
                &labels,
                pos2(edge - u, y - u),
                Align2::RIGHT_CENTER,
                &part.instrument,
                1.15 * u,
                soft,
            );
            for j in 0..5 {
                let y = y - u * j as f32;
                page.line_segment(
                    [pos2(edge, y), pos2(r.left() + x, y)],
                    Stroke::new(1_f32, soft.gamma_multiply(0.64)),
                );
            }
            for b in bars
                .iter()
                .filter(|b| b.right > view.left() && b.left < view.right())
            {
                let b = Bar {
                    left: b.left + r.left(),
                    start: b.start + r.left(),
                    right: b.right + r.left(),
                    ..*b
                };
                let a = start_of(b.number);
                let end = p.meter.bar_end(b.number);
                let cursor = if current == b.number {
                    Some(b.at((beat - a) * DIV as f32))
                } else {
                    None
                };
                if i == 0 {
                    let marker = p
                        .cues
                        .iter()
                        .find(|c| o.markers && !c.lyric && (a..end).contains(&c.start));
                    text(
                        &page,
                        pos2(b.left + u, r.top() + u * 2.),
                        Align2::LEFT_CENTER,
                        format!("{}    {}", b.number, marker.map_or("", |c| c.text.as_str())),
                        1.35 * u,
                        soft,
                    );
                    if let Some(px) = cursor {
                        page.vline(
                            px,
                            r.y_range(),
                            Stroke::new(1.5_f32, if o.paper { Color32::DARK_GREEN } else { MINT }),
                        );
                    }
                    if let Some(pos) = hit.interact_pointer_pos().filter(|pos| {
                        hit.clicked() && pos.x >= edge && (b.left..b.right).contains(&pos.x)
                    }) {
                        seek =
                            Some(a + (end - a) * ((pos.x - b.start) / (b.right - b.start)).max(0.));
                    }
                }
                for x in [b.left, b.right] {
                    pen.stroke(pos2(x, y - 4. * u), pos2(x, y))
                }
                let lane_rect =
                    Rect::from_min_max(pos2(b.left, r.top() + top), pos2(b.right, r.top() + end_y));
                let staff = page.with_clip_rect(page.clip_rect().intersect(lane_rect));
                Pen {
                    p: &staff,
                    ink,
                    soft,
                    u,
                }
                .bar(part, &measure(p, t, b.number, o), &b, o, y, bottom);
            }
        }
    });
    seek
}
