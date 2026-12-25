//! Drawing notes: the pen, the brush, the eraser and chord shapes.
//!
//! A stroke is worked out again from its own points on every frame, on top of
//! the notes that were there when it began. So it can change its mind about
//! pitch, length and loudness, and Esc takes all of it back.

use super::*;
use std::collections::BTreeMap;

/// What the main button does on empty space in the piano roll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pen {
    #[default]
    Select,
    Draw,
    Paint,
    Erase,
}
impl Pen {
    pub(super) const ALL: [(Self, Icon, &str, &str); 4] = [
        (
            Self::Select,
            Icon::Pointer,
            "Select",
            "Select · Click to write a note. Drag a box to select.",
        ),
        (
            Self::Draw,
            Icon::Pen,
            "Draw",
            "Draw · Press to write a note. Drag sideways for its length, up or down for its pitch.",
        ),
        (
            Self::Paint,
            Icon::Brush,
            "Paint",
            "Paint · Drag to write a run of notes that follows the pointer. Hold Shift to stay on one pitch.",
        ),
        (
            Self::Erase,
            Icon::Eraser,
            "Erase",
            "Erase · Drag over notes to remove them. The right button does this with any tool.",
        ),
    ];
    /// This tool, or back to selecting when it was already chosen.
    pub(crate) fn toggle(&mut self, to: Self) {
        *self = if *self == to { Self::Select } else { to };
    }
}

/// What one press writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stamp {
    #[default]
    Note,
    /// Every other note of the key, this many of them.
    InKey(u8),
    /// These semitones above the lowest note.
    Fixed(&'static [u8]),
}
const SHAPES: [(&str, &str, &[u8]); 16] = [
    ("Fifth", "5", &[0, 7]),
    ("Octave", " octave", &[0, 12]),
    ("Major", "", &[0, 4, 7]),
    ("Minor", "m", &[0, 3, 7]),
    ("Diminished", "dim", &[0, 3, 6]),
    ("Augmented", "aug", &[0, 4, 8]),
    ("Sus2", "sus2", &[0, 2, 7]),
    ("Sus4", "sus4", &[0, 5, 7]),
    ("Add 9", "add9", &[0, 4, 7, 14]),
    ("Major 7", "maj7", &[0, 4, 7, 11]),
    ("Dominant 7", "7", &[0, 4, 7, 10]),
    ("Minor 7", "m7", &[0, 3, 7, 10]),
    ("Half-diminished 7", "m7b5", &[0, 3, 6, 10]),
    // Only the key makes these.
    ("", "dim7", &[0, 3, 6, 9]),
    ("", "m(maj7)", &[0, 3, 7, 11]),
    ("", "maj7#5", &[0, 4, 8, 11]),
];

impl Stamp {
    fn name(self) -> &'static str {
        match self {
            Self::Note => "Single notes",
            Self::InKey(3) => "Chord in key",
            Self::InKey(_) => "7th chord in key",
            Self::Fixed(shape) => (SHAPES.iter())
                .find(|s| s.2 == shape)
                .map_or("Chord", |s| s.0),
        }
    }
    /// The pitches that go with a root. Ones above the keyboard are left out.
    fn pitches(self, root: u8, key: Option<SongKey>) -> Vec<u8> {
        let above: Vec<u8> = match self {
            Self::Note => vec![0],
            Self::Fixed(shape) => shape.to_vec(),
            Self::InKey(count) => {
                let steps = key.map_or([0, 2, 4, 5, 7, 9, 11], SongKey::seven);
                let tonic = key.map_or(root % 12, SongKey::root);
                let from = (root % 12 + 12 - tonic) % 12;
                let degree = steps.iter().rposition(|&s| s <= from).unwrap_or(0);
                (0..usize::from(count))
                    .map(|k| {
                        let at = degree + 2 * k;
                        steps[at % 7] + 12 * (at / 7) as u8 - steps[degree]
                    })
                    .collect()
            }
        };
        above
            .into_iter()
            .map(|d| root + d)
            .filter(|p| *p < 128)
            .collect()
    }
}

/// The closest pitch in a scale, the lower one on a tie.
pub(super) fn into_key(pitch: u8, mask: &[bool; 12]) -> u8 {
    let p = i32::from(pitch);
    (0..12)
        .flat_map(|d| [p - d, p + d])
        .find(|&q| (0..128).contains(&q) && mask[q as usize % 12])
        .map_or(pitch, |q| q as u8)
}
/// Moves by steps of a scale. A note outside it joins at the first step.
fn climb(pitch: u8, by: i32, mask: &[bool; 12]) -> u8 {
    let mut p = i32::from(pitch);
    for _ in 0..by.abs() {
        let next = (1..=12)
            .map(|d| p + d * by.signum())
            .find(|&q| mask[q.rem_euclid(12) as usize]);
        match next {
            Some(q) if (0..128).contains(&q) => p = q,
            _ => break,
        }
    }
    p as u8
}
/// How many steps of a scale lie between two of its notes.
fn steps_between(from: u8, to: u8, mask: &[bool; 12]) -> i32 {
    let passed = from.min(to)..from.max(to);
    let count = passed.filter(|&p| mask[usize::from(p + 1) % 12]).count() as i32;
    if to < from { -count } else { count }
}

/// What the grid looks like under the pointer.
pub(super) struct Sheet<'a> {
    pub grid: Snap,
    pub meter: &'a MeterMap,
    /// Where the clip starts in the song, and its length.
    pub origin: f32,
    pub length: f32,
    /// Points per beat and per pitch.
    pub scale: Vec2,
}
impl Sheet<'_> {
    fn cell(&self, beat: f32) -> (f32, f32) {
        let (a, b) = self
            .grid
            .cell(self.meter, self.origin, self.origin + beat.max(0.));
        (a - self.origin, b - self.origin)
    }
}

/// One held press of the pen or the brush.
pub(crate) struct Sketch {
    before: SharedList<Note>,
    paint: bool,
    /// The cell under the press.
    cell: (f32, f32),
    /// The press and the newest point, in beats and rows from the top.
    press: Vec2,
    last: Vec2,
    /// The row that is held. It only lets go well outside, so a shaky hand
    /// stays on its note.
    row: i32,
    /// The drag set a length of its own.
    sizing: bool,
    long: f32,
    /// How far apart painted notes start, and the row of each.
    slot: f32,
    rows: BTreeMap<i32, i32>,
    velocity: f32,
    /// The length and loudness of the next note before the stroke.
    was: (f32, f32),
    heard: Vec<u8>,
    cancelled: bool,
}
const HOLD: f32 = 0.25;

impl Sketch {
    fn hold(row: &mut i32, at: f32) {
        if at < *row as f32 - HOLD || at > *row as f32 + 1. + HOLD {
            *row = (at.floor() as i32).clamp(0, 127);
        }
    }
    /// Follows the pointer.
    fn track(&mut self, to: Vec2, sheet: &Sheet, level: bool) {
        let moved = (to - self.press) * sheet.scale;
        if self.paint {
            let by = (to - self.last) * sheet.scale / vec2(4., sheet.scale.y / 4.);
            let count = by.abs().max_elem().ceil().clamp(1., 4096.) as usize;
            for k in 1..=count {
                let at = self.last + (to - self.last) * (k as f32 / count as f32);
                if !level {
                    Self::hold(&mut self.row, at.y);
                }
                let slot = ((at.x - self.cell.0) / self.slot + 1e-3).floor() as i32;
                let start = self.cell.0 + slot as f32 * self.slot;
                if start > -1e-3 && start < sheet.length - 1e-3 {
                    self.rows.insert(slot, self.row);
                }
            }
        } else {
            if !level {
                Self::hold(&mut self.row, to.y);
            }
            self.sizing |= moved.x.abs() > 6. && moved.x.abs() > moved.y.abs();
        }
        self.last = to;
    }
    /// Start, length and row of every note in the stroke.
    fn notes(&self, sheet: &Sheet) -> Vec<(f32, f32, i32)> {
        let (left, right) = self.cell;
        if self.paint {
            let start = |slot: i32| (left + slot as f32 * self.slot).max(0.);
            return (self.rows.iter())
                .map(|(&slot, &row)| (start(slot), self.long.min(self.slot), row))
                .collect();
        }
        if !self.sizing {
            return vec![(left, self.long, self.row)];
        }
        let (from, to) = if self.last.x < left {
            (sheet.cell(self.last.x).0, right.max(left + MIN_NOTE_BEATS))
        } else {
            let at = sheet.origin + self.last.x;
            let end = sheet.grid.snap(sheet.meter, sheet.origin, at) - sheet.origin;
            (left, end.max(right).min(sheet.length))
        };
        vec![(from, (to - from).max(MIN_NOTE_BEATS), self.row)]
    }
}

/// Adds notes that neither double nor run into others at the same pitch.
fn lay(notes: &mut SharedList<Note>, new: Note, length: f32) {
    let end = (new.start + new.duration).min(length);
    let same = notes.iter().filter(|n| n.pitch == new.pitch);
    let mut to = end;
    for n in same {
        if n.start <= new.start + 1e-3 && n.start + n.duration > new.start + 1e-3 {
            return;
        }
        if n.start > new.start {
            to = to.min(n.start);
        }
    }
    let duration = (to - new.start).max(MIN_NOTE_BEATS);
    if new.start + duration <= length + 1e-3 {
        notes.push(Note { duration, ..new });
    }
}

/// The eraser: waiting for the right button to move, or at this point.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Eraser {
    Armed,
    At(Vec2),
}

impl Studio {
    fn key_here(&self, beat: f32) -> Option<SongKey> {
        let origin = self.selected().map_or(0., |c| c.start);
        SongKey::parse(self.project.key_at(origin + beat))
    }
    /// The pitches that a press on this row writes.
    pub(super) fn stamped(&self, row: i32, beat: f32) -> Vec<u8> {
        let pitch = (127 - row).clamp(0, 127) as u8;
        let key = self.key_here(beat);
        let root = match (key, self.stamp) {
            (Some(k), Stamp::InKey(_)) => {
                let mut mask = [false; 12];
                for s in k.seven() {
                    mask[usize::from(k.root() + s) % 12] = true;
                }
                into_key(pitch, &mask)
            }
            (Some(k), _) if self.in_key => into_key(pitch, &k.mask()),
            _ => pitch,
        };
        self.stamp.pitches(root, key)
    }
    /// "F4", or the name of the chord.
    fn stamp_name(&self, pitches: &[u8], beat: f32) -> String {
        let Some(&root) = pitches.first() else {
            return String::new();
        };
        let origin = self.selected().map_or(0., |c| c.start);
        let name = pitch_name_in(root, self.project.key_at(origin + beat));
        let shape: Vec<_> = pitches.iter().map(|p| p - root).collect();
        match SHAPES.iter().find(|s| s.2 == shape) {
            Some(s) => format!(
                "{}{}",
                name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-'),
                s.1
            ),
            None => name,
        }
    }

    pub(super) fn begin_sketch(&mut self, at: Vec2, sheet: &Sheet) {
        let cell = sheet.cell(at.x);
        if at.x < 0. || cell.0 >= sheet.length {
            return;
        }
        let long = self.length.max(MIN_NOTE_BEATS);
        let wide = cell.1 - cell.0;
        let row = (at.y.floor() as i32).clamp(0, 127);
        self.sketch = Some(Sketch {
            before: self.selected().unwrap().notes.clone(),
            paint: self.pen == Pen::Paint,
            cell,
            press: at,
            last: at,
            row,
            sizing: false,
            long,
            slot: if wide > 0. {
                (long / wide - 1e-3).ceil().max(1.) * wide
            } else {
                long
            },
            rows: BTreeMap::from([(0, row)]),
            velocity: self.velocity,
            was: (self.length, self.velocity),
            heard: vec![],
            cancelled: false,
        });
        self.release_track();
    }

    /// Moves the stroke along and writes it. Returns what to show beside it.
    pub(super) fn sketch(&mut self, to: Option<Vec2>, sheet: &Sheet, ctx: &Context) -> String {
        let Some(mut s) = self.sketch.take() else {
            return String::new();
        };
        let (level, stop) = ctx.input(|i| {
            let straight = s.paint && i.modifiers.shift;
            (straight, i.key_pressed(Key::Escape))
        });
        s.cancelled |= stop;
        if s.cancelled {
            let c = self.selected_mut().unwrap();
            if c.notes[..] != s.before[..] {
                c.notes = s.before.clone();
            }
            (self.length, self.velocity) = s.was;
            self.note = None;
            self.notes_selected.clear();
            self.sketch = Some(s);
            return String::new();
        }
        if let Some(to) = to {
            s.track(to, sheet, level);
        }
        let strokes = s.notes(sheet);
        let mut notes = s.before.clone();
        let mut newest = vec![];
        for &(start, long, row) in &strokes {
            let pitches = self.stamped(row, start);
            for &p in &pitches {
                let n = Note::new(p, start, long.max(MIN_NOTE_BEATS), s.velocity);
                lay(&mut notes, n, sheet.length);
            }
            if row == s.row || newest.is_empty() {
                newest = pitches;
            }
        }
        let (first, long) = (s.before.len(), strokes.last().map_or(s.long, |n| n.1));
        let beat = strokes.last().map_or(0., |n| n.0);
        let name = self.stamp_name(&newest, beat);
        let tip = if s.paint {
            let count = strokes.len();
            let s = if count == 1 { "" } else { "s" };
            format!("{name} · {count} note{s}")
        } else {
            format!("{name} · {}", Snap::length_label(long.into()))
        };
        let tip = format!("{tip} · Vel {:.0}%", s.velocity * 100.);
        if newest != s.heard {
            for &p in &newest {
                self.audition_note(p, s.velocity);
            }
            s.heard = newest;
        }
        self.notes_selected = (first..notes.len()).collect();
        self.note = self.notes_selected.first().copied();
        let c = self.selected_mut().unwrap();
        if c.notes[..] != notes[..] {
            c.notes = notes;
            self.ghost.roll(beat, s.heard.first().copied(), false);
        }
        self.velocity = s.velocity;
        if !s.paint {
            self.length = long;
        }
        self.sketch = Some(s);
        tip
    }

    /// One click with the selection tool.
    pub(super) fn write_note(&mut self, row: i32, beat: f32, length: f32) {
        let pitches = self.stamped(row, beat);
        let (long, velocity) = (self.length.max(MIN_NOTE_BEATS), self.velocity);
        let c = self.selected_mut().unwrap();
        let first = c.notes.len();
        for &p in &pitches {
            lay(&mut c.notes, Note::new(p, beat, long, velocity), length);
        }
        let last = c.notes.len();
        self.note = (last > first).then_some(first);
        self.notes_selected = (first..last).collect();
        self.ghost.roll(beat, pitches.first().copied(), false);
        for p in pitches {
            self.audition_note(p, velocity);
        }
    }

    /// The wheel makes held notes louder or softer. Taken before the view can
    /// scroll with it.
    pub(super) fn held_wheel(&mut self, ui: &Ui) {
        let held = self.sketch.is_some() || self.note_drag.is_some();
        if !held || !ui.input(|i| i.pointer.primary_down()) {
            return;
        }
        let by = ui
            .input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta))
            .y
            / 800.;
        if by == 0. {
            return;
        }
        if let Some(s) = &mut self.sketch {
            s.velocity = (s.velocity + by).clamp(0.05, 1.);
        } else {
            self.shift_velocities(by);
        }
    }

    /// The right button erases once it moves. The left one does with the eraser.
    pub(super) fn arm_eraser(
        &self,
        ui: &Ui,
        over: bool,
        pen: bool,
        spot: &impl Fn(Pos2) -> Vec2,
    ) -> Option<Eraser> {
        let (left, right, new, press, now, still) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.primary_down(),
                p.secondary_down(),
                (p.primary_pressed(), p.secondary_pressed()),
                p.press_origin(),
                p.interact_pos(),
                p.could_any_button_be_click(),
            )
        });
        let from = spot(press?);
        match self.eraser {
            _ if !left && !right => None,
            None if over && pen && new.0 && self.pen == Pen::Erase => Some(Eraser::At(from)),
            None if over && new.1 && !left => Some(Eraser::Armed),
            Some(Eraser::Armed) if !still && (now? - press?).length() > 6. => {
                Some(Eraser::At(from))
            }
            other => other,
        }
    }

    /// Shows the notes a click would write here.
    pub(super) fn preview_note(
        &self,
        p: &Painter,
        at: Option<Vec2>,
        sheet: &Sheet,
        corner: Pos2,
        picks: bool,
    ) {
        let Some(at) = at.filter(|_| !picks && self.pen != Pen::Erase) else {
            return;
        };
        let start = sheet.cell(at.x).0;
        if start < 0. || start >= sheet.length {
            return;
        }
        let long = self.length.min(sheet.length - start);
        let key = self.project.key_at(sheet.origin + start);
        for pitch in self.stamped(at.y.floor() as i32, start) {
            let top = f32::from(127 - pitch) * sheet.scale.y;
            let r = Rect::from_min_size(
                corner + vec2(start * sheet.scale.x + 1., top + 1.),
                vec2((long * sheet.scale.x - 2.).max(3.), sheet.scale.y - 2.),
            );
            p.rect(
                r,
                0.,
                FG.gamma_multiply(0.13),
                Stroke::new(1_f32, FG.gamma_multiply(0.45)),
                StrokeKind::Inside,
            );
            if r.width() > 28. && r.height() > 10. {
                let name = pitch_name_in(pitch, key);
                text(
                    p,
                    r.left_center() + vec2(4., 0.),
                    Align2::LEFT_CENTER,
                    name,
                    10.,
                    FG,
                );
            }
        }
    }

    /// Scrolls while a stroke or a note is held at the edge of the view.
    pub(super) fn pull_view(&self, ui: &Ui, at: Option<Pos2>, press: Option<Pos2>) {
        let held = self.sketch.is_some()
            || self.note_drag.is_some()
            || matches!(self.eraser, Some(Eraser::At(_)));
        if held
            && let (Some(at), Some(press)) = (at, press)
            && (at - press).length() > 12.
        {
            let by = selection::edge_pull(at, ui.clip_rect());
            // Resting near an edge without pushing at it leaves the view alone.
            let by = vec2(
                if (at.x - press.x).abs() > 12. {
                    by.x
                } else {
                    0.
                },
                if (at.y - press.y).abs() > 12. {
                    by.y
                } else {
                    0.
                },
            );
            if by != Vec2::ZERO {
                ui.scroll_with_delta_animation(-by, style::ScrollAnimation::none());
                ui.ctx().request_repaint();
            }
        }
    }

    /// Removes every note between two points.
    pub(super) fn erase(&mut self, from: Vec2, to: Vec2, scale: Vec2) {
        let Some(c) = self.selected_mut() else { return };
        let count = ((to - from) * scale / vec2(3., scale.y / 4.)).abs();
        let count = count.max_elem().ceil().clamp(1., 4096.) as usize;
        let points: Vec<_> = (0..=count)
            .map(|k| from + (to - from) * (k as f32 / count as f32))
            .collect();
        // A very short note is still as wide as it is drawn.
        let least = 3. / scale.x;
        let gone = |n: &Note| {
            let row = f32::from(127 - n.pitch);
            points.iter().any(|p| {
                (row..row + 1.).contains(&p.y)
                    && p.x >= n.start
                    && p.x < n.start + n.duration.max(least)
            })
        };
        if c.notes.iter().any(gone) {
            c.notes.retain(|n| !gone(n));
            self.note = None;
            self.notes_selected.clear();
        }
    }

    /// Moves the selection up or down. In a key it moves by the steps of the
    /// key, so a chord stays in it.
    pub(crate) fn move_pitch(&mut self, from: u8, to: u8) {
        let at = self
            .note
            .and_then(|i| Some(self.selected()?.notes.get(i)?.start));
        let key = self.key_here(at.unwrap_or(0.)).filter(|_| self.in_key);
        let Some(mask) = key.map(SongKey::mask) else {
            self.shift_notes(0., i16::from(to) - i16::from(from), 0.);
            return;
        };
        let by = steps_between(into_key(from, &mask), into_key(to, &mask), &mask);
        self.climb_notes(by, &mask);
    }
    fn climb_notes(&mut self, by: i32, mask: &[bool; 12]) {
        let ids = self.note_indices();
        let Some(c) = self.selected_mut() else { return };
        // All of them move or none do.
        let fits = |p: u8| {
            let there = climb(p, by, mask);
            by == 0 || climb(p, by - by.signum(), mask) != there
        };
        if by != 0 && ids.iter().all(|&i| fits(c.notes[i].pitch)) {
            for i in ids {
                c.notes[i].pitch = climb(c.notes[i].pitch, by, mask);
            }
        }
    }
    /// An arrow key.
    pub(crate) fn nudge_pitch(&mut self, by: i16) {
        let at = self
            .note
            .and_then(|i| Some(self.selected()?.notes.get(i)?.start));
        let key = self.key_here(at.unwrap_or(0.)).filter(|_| self.in_key);
        match key {
            Some(k) if by.abs() == 1 => self.climb_notes(by.into(), &k.mask()),
            _ => self.shift_notes(0., by, 0.),
        }
    }

    /// The tools, the chord menu and the key switch.
    pub(super) fn pens(&mut self, ui: &mut Ui) {
        let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 2.);
        for (pen, icon, name, hint) in Pen::ALL {
            if tool_choice(ui, icon, name, hint, self.pen == pen).clicked() {
                self.pen = pen;
            }
        }
        ui.spacing_mut().item_spacing.x = gap;
        let origin = self.selected().map_or(0., |c| c.start);
        let known = SongKey::parse(self.project.key_at(origin)).is_some();
        let label = if self.stamp == Stamp::Note {
            "Chords"
        } else {
            self.stamp.name()
        };
        ui.ink_menu_button(label, |ui| {
            ui.set_min_width(150.);
            let mut row = |ui: &mut Ui, stamp: Stamp, on: bool| {
                let hit =
                    ui.add_enabled(on, InkButton::selectable(self.stamp == stamp, stamp.name()));
                if hit.on_disabled_hover_text("Set a song key first").clicked() {
                    self.stamp = stamp;
                    ui.close();
                }
            };
            row(ui, Stamp::Note, true);
            row(ui, Stamp::InKey(3), known);
            row(ui, Stamp::InKey(4), known);
            ui.separator();
            for (name, _, shape) in SHAPES {
                if !name.is_empty() {
                    row(ui, Stamp::Fixed(shape), true);
                }
            }
        });
        ui.add_enabled_ui(known, |ui| {
            let hit = ui
                .add(
                    InkButton::selectable(self.in_key && known, "In key").frame_when_inactive(true),
                )
                .on_hover_text("Notes you draw or move land in the song's key")
                .on_disabled_hover_text("Set a song key first");
            if hit.clicked() {
                self.in_key ^= true;
            }
        });
    }
}

/// A small label beside the pointer.
pub(super) fn tag(p: &Painter, at: Pos2, words: &str) {
    if words.is_empty() {
        return;
    }
    let g = p.layout_no_wrap(words.into(), FontId::proportional(12.), FG);
    let size = g.size() + vec2(14., 8.);
    let room = p.clip_rect();
    let mut min = at + vec2(14., -size.y - 10.);
    if min.y < room.top() {
        min.y = at.y + 18.;
    }
    min.x = min.x.min(room.right() - size.x - 4.).max(room.left() + 2.);
    let r = Rect::from_min_size(min, size);
    p.rect(r, 4., BASE, Stroke::new(1_f32, BORDER), StrokeKind::Inside);
    p.galley(ink_origin(&g, r.center(), Align::Center), g, FG);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Option<SongKey> {
        SongKey::parse(name)
    }

    #[test]
    fn chords_in_key_have_the_right_quality() {
        let triad = |root| Stamp::InKey(3).pitches(root, key("F minor"));
        assert_eq!(triad(53), [53, 56, 60]);
        assert_eq!(triad(56), [56, 60, 63]);
        assert_eq!(triad(55), [55, 58, 61]);
        // The root can sit below the tonic of its octave.
        assert_eq!(triad(48), [48, 51, 55]);
        assert_eq!(
            Stamp::InKey(4).pitches(55, key("C major")),
            [55, 59, 62, 65]
        );
        assert_eq!(Stamp::Fixed(&[0, 4, 7]).pitches(124, None), [124]);
    }

    #[test]
    fn scale_steps_go_there_and_back() {
        for name in ["F minor", "C major", "A minor pentatonic", "D dorian"] {
            let mask = key(name).unwrap().mask();
            let tones: Vec<u8> = (20..100).filter(|&p| mask[usize::from(p) % 12]).collect();
            for (i, &a) in tones.iter().enumerate() {
                assert_eq!(into_key(a, &mask), a);
                for (j, &b) in tones.iter().enumerate().skip(i.saturating_sub(9)).take(18) {
                    let by = steps_between(a, b, &mask);
                    assert_eq!(by, j as i32 - i as i32, "{name} {a} {b}");
                    assert_eq!(climb(a, by, &mask), b);
                }
            }
        }
        let mask = key("C major").unwrap().mask();
        assert_eq!(into_key(61, &mask), 60);
        assert_eq!(climb(127, 1, &mask), 127);
    }

    #[test]
    fn new_notes_never_double_or_run_into_the_same_pitch() {
        let mut notes = SharedList::from(vec![Note::new(60, 1., 1., 0.5)]);
        lay(&mut notes, Note::new(60, 1.5, 1., 0.5), 4.);
        lay(&mut notes, Note::new(60, 1., 1., 0.5), 4.);
        assert_eq!(notes.len(), 1);
        lay(&mut notes, Note::new(60, 0., 2., 0.5), 4.);
        lay(&mut notes, Note::new(60, 3.5, 2., 0.5), 4.);
        lay(&mut notes, Note::new(62, 1., 1., 0.5), 4.);
        let long: Vec<_> = notes.iter().map(|n| (n.start, n.duration)).collect();
        assert_eq!(long, [(1., 1.), (0., 1.), (3.5, 0.5), (1., 1.)]);
    }
}
