//! Engraves each part once per edit. Playback only moves the finished page, so
//! scrolling never lays anything out. All distances are in staff spaces.
use super::{chords::Diagram, hands::*, *};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, mpsc},
};

/// Room for a name, the string marks and the frets of a chord diagram.
pub(super) const DIAGRAM: f32 = 13.4;
/// From one string of a diagram to the next.
pub(super) const ACROSS: f32 = 1.45;
/// Bars before a chord that comes back is drawn in full again.
const REMIND: usize = 8;
/// Clear space between anything in neighbouring columns.
const GAP: f32 = 0.32;
const HEAD: f32 = 0.59;
pub(super) const STRING: f32 = 1.5;
/// Beyond this many notes a page is laid out in the background.
const MANY: usize = 12_000;

/// Something drawn at a moment in a bar. `y` runs down from the bottom line.
#[derive(Clone)]
pub(super) struct Mark {
    pub tick: i32,
    pub dx: f32,
    pub y: f32,
    pub ink: Ink,
}
#[derive(Clone)]
pub(super) enum Ink {
    Glyph(char),
    /// A rest for the whole bar, centred in it.
    Silence,
    Dot,
    Ring,
    Line {
        tick: i32,
        dx: f32,
        y: f32,
        width: f32,
    },
    Tie {
        tick: i32,
        bend: f32,
    },
    Beam(Box<Beam>),
    Text {
        text: String,
        size: f32,
        soft: bool,
    },
    /// A fret, in brackets when it only rings on.
    Fret {
        text: String,
        held: bool,
    },
    /// A note name, in rows under the staff.
    Name(usize, String),
}
#[derive(Clone)]
pub(super) struct Stem {
    pub tick: i32,
    pub y: f32,
    pub levels: u8,
}
/// Stems that share a beam. Tips lie on a straight line between both ends.
#[derive(Clone)]
pub(super) struct Beam {
    pub stems: Vec<Stem>,
    pub dx: f32,
    /// Up is negative, like the page.
    pub dir: f32,
    pub from: f32,
    pub to: f32,
    pub count: Option<&'static str>,
}
struct Room {
    tick: i32,
    left: f32,
    right: f32,
}
#[derive(Default)]
struct Engraved {
    marks: Vec<Mark>,
    room: Vec<Room>,
    chords: Vec<(i32, Diagram)>,
    /// Diagrams keep clear of each other, not of the notes below.
    above: Vec<Room>,
}
pub(super) struct Staff {
    pub clef: Clef,
    /// The strings of a tab staff. Zero for five lines.
    pub strings: usize,
    /// How the strings under the diagrams are tuned.
    pub open: &'static [u8],
    pub top: f32,
    pub bottom: f32,
    /// Where note names start.
    pub floor: f32,
    bars: Vec<Engraved>,
}
impl Staff {
    pub fn chords(&self, bar: usize) -> &[(i32, Diagram)] {
        &self.bars[bar].chords
    }
    pub fn marks(&self, bar: usize) -> &[Mark] {
        &self.bars[bar].marks
    }
    pub fn lines(&self) -> (usize, f32) {
        if self.strings > 0 {
            (self.strings, STRING)
        } else {
            (5, 1.)
        }
    }
    /// How far a meter moves up to sit in the middle of a tab staff.
    pub fn meter_lift(&self) -> f32 {
        self.height() / 2. - 2.
    }
    pub fn height(&self) -> f32 {
        let (n, gap) = self.lines();
        (n - 1) as f32 * gap
    }
}
/// The gap a fret number leaves in its string.
pub(super) fn fret_width(text: &str) -> f32 {
    let narrow = text.bytes().filter(|b| matches!(b, b'(' | b')')).count();
    0.3 + 0.72 * (text.len() - narrow) as f32 + 0.5 * narrow as f32
}
/// The staves of one part.
pub(super) struct Row {
    pub staves: Vec<Staff>,
    /// Named when it is not the usual one.
    pub tuning: Option<&'static str>,
    /// Sharps or flats in each bar.
    pub fifths: Vec<i32>,
}
pub(super) struct Bar {
    pub number: u32,
    pub beat: f32,
    pub len: i32,
    pub sig: Signature,
    /// The key or the meter changes here.
    pub change: bool,
    pub left: f32,
    pub right: f32,
    /// Room at the left for a new key or meter.
    pub signs: f32,
    columns: Vec<(i32, f32)>,
}
impl Bar {
    /// The same bar on a printed line, `by` times as wide and with `from` at zero.
    pub fn stretched(&self, from: f32, by: f32) -> Self {
        let x = |v: f32| (v - from) * by;
        Self {
            left: x(self.left),
            right: x(self.right),
            columns: self.columns.iter().map(|c| (c.0, x(c.1))).collect(),
            ..*self
        }
    }
    pub fn at(&self, tick: i32) -> f32 {
        if tick >= self.len {
            return self.right;
        }
        let i = self.columns.partition_point(|c| c.0 <= tick).max(1) - 1;
        let (t, x) = self.columns[i];
        if t == tick {
            return x;
        }
        let (u, y) = self
            .columns
            .get(i + 1)
            .copied()
            .unwrap_or((self.len, self.right));
        x + (y - x) * (tick - t) as f32 / (u - t) as f32
    }
    pub fn start(&self) -> f32 {
        self.columns[0].1
    }
}
pub(super) struct Page {
    pub bars: Vec<Bar>,
    pub rows: Vec<Arc<Row>>,
    pub width: f32,
}
impl Page {
    pub fn bar(&self, number: u32) -> Option<&Bar> {
        self.bars
            .get(number.checked_sub(self.bars.first()?.number)? as usize)
    }
    /// Each moment of a bar in order, ending where the next bar starts.
    pub fn path(&self, i: usize) -> impl Iterator<Item = (i32, f32)> + '_ {
        let b = &self.bars[i];
        let end = self.bars.get(i + 1).map_or(b.right, Bar::start);
        b.columns
            .iter()
            .copied()
            .chain(std::iter::once((b.len, end)))
    }
    /// Where the music is at a beat: on each note exactly when it sounds, and
    /// never jumping in between.
    pub fn at(&self, beat: f32) -> f32 {
        let i = self.bars.partition_point(|b| b.beat <= beat).max(1) - 1;
        let tick = ((beat - self.bars[i].beat) * DIV as f32).max(0.);
        let mut last = (0, self.bars[i].start());
        for next in self.path(i) {
            if next.0 as f32 > tick {
                let t = (tick - last.0 as f32) / (next.0 - last.0).max(1) as f32;
                return last.1 + (next.1 - last.1) * t;
            }
            last = next;
        }
        last.1
    }
    /// The beat under a point on the page.
    pub fn beat(&self, x: f32) -> f32 {
        let i = self.bars.partition_point(|b| b.left <= x).max(1) - 1;
        let mut last = (0, self.bars[i].start());
        for next in self.path(i) {
            if next.1 > x {
                let t = ((x - last.1) / (next.1 - last.1).max(1e-3)).max(0.);
                let tick = last.0 as f32 + (next.0 - last.0) as f32 * t;
                return self.bars[i].beat + tick / DIV as f32;
            }
            last = next;
        }
        self.bars[i].beat + (self.bars[i].len - 1) as f32 / DIV as f32
    }
}

/// Everything a part's engraving depends on.
#[derive(Clone, PartialEq)]
struct Source {
    instrument: String,
    clef: Clef,
    shift: i32,
    view: View,
    tuning: Option<usize>,
    clips: SharedList<Clip>,
}
#[derive(Clone, PartialEq)]
struct Shared {
    first: u32,
    last: u32,
    grid: i32,
    flags: [bool; 7],
    meter: MeterMap,
    key: String,
    keys: SharedList<KeyChange>,
    bpm: f32,
}
type Known = Vec<(Source, Arc<Row>)>;
#[derive(Default)]
struct Cache {
    shared: Option<Shared>,
    rows: Known,
    page: Option<Arc<Page>>,
    job: Option<mpsc::Receiver<(Shared, Known, Arc<Page>)>>,
}
/// The finished page, kept until something on it changes.
#[derive(Clone, Default)]
pub(super) struct Engraving(Arc<Mutex<Cache>>);

impl Engraving {
    /// A page is still being laid out in the background.
    pub fn busy(&self) -> bool {
        let cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        cache.job.is_some()
    }
}

/// The page for these bars. None while a very long song is first laid out.
pub(super) fn page(p: &Project, o: &Score, first: u32, last: u32) -> Option<Arc<Page>> {
    let shared = Shared {
        first,
        last,
        grid: o.grid,
        flags: [
            o.concert, o.names, o.fingers, o.chords, o.muted, o.thirds, o.even,
        ],
        meter: p.meter.clone(),
        key: p.key.clone(),
        keys: p.keys.clone(),
        bpm: p.bpm,
    };
    let wanted: Vec<_> = o
        .active(p)
        .map(|(part, t)| {
            let source = Source {
                instrument: part.instrument.clone(),
                clef: part.clef,
                shift: part.shift,
                view: part.view,
                tuning: part.tuning,
                clips: t.clips.clone(),
            };
            (source, part, t)
        })
        .collect();
    let mut cache = o.engraving.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(job) = &cache.job {
        match job.try_recv() {
            Ok((shared, rows, page)) => {
                cache.shared = Some(shared);
                cache.rows = rows;
                cache.page = Some(page);
                cache.job = None;
            }
            Err(mpsc::TryRecvError::Empty) => return cache.page.clone(),
            Err(_) => cache.job = None,
        }
    }
    let same = cache.shared.as_ref() == Some(&shared);
    if same
        && cache.page.is_some()
        && cache
            .rows
            .iter()
            .map(|r| &r.0)
            .eq(wanted.iter().map(|w| &w.0))
    {
        return cache.page.clone();
    }
    let known = |source: &Source| {
        same.then(|| cache.rows.iter().find(|r| r.0 == *source))
            .flatten()
            .map(|r| r.1.clone())
    };
    let todo: Vec<_> = wanted
        .into_iter()
        .map(|(source, part, t)| (known(&source), source, part, t))
        .collect();
    let notes: usize = todo
        .iter()
        .filter(|t| t.0.is_none())
        .flat_map(|t| t.3.clips.iter().map(|c| c.notes.len()))
        .sum();
    if notes > MANY {
        // Never hold up a frame, however long the song is.
        let (send, receive) = mpsc::channel();
        let todo: Vec<_> = todo
            .into_iter()
            .map(|(known, source, part, t)| (known, source, part.clone(), t.clone()))
            .collect();
        let project = Project {
            meter: p.meter.clone(),
            key: p.key.clone(),
            keys: p.keys.clone(),
            tempo: p.tempo.clone(),
            bpm: p.bpm,
            ..Project::default()
        };
        let mut o = o.clone();
        o.engraving = Engraving::default();
        o.parts.clear();
        let spawned = std::thread::Builder::new()
            .name("Vibe engraving".into())
            .spawn(move || {
                let rows = crate::parallel::map(todo, |(known, source, part, t)| {
                    let row =
                        known.unwrap_or_else(|| Arc::new(row(&project, &part, &t, &shared, &o)));
                    (source, row)
                });
                let staves = rows.iter().map(|r| r.1.clone()).collect();
                let page = space(&project, first, last, o.even, staves);
                let _ = send.send((shared, rows, Arc::new(page)));
            });
        if spawned.is_ok() {
            cache.job = Some(receive);
        }
        return cache.page.clone();
    }
    let rows: Known = todo
        .into_iter()
        .map(|(known, source, part, t)| {
            let row = known.unwrap_or_else(|| Arc::new(row(p, part, t, &shared, o)));
            (source, row)
        })
        .collect();
    let staves = rows.iter().map(|r| r.1.clone()).collect();
    let page = Arc::new(space(p, first, last, o.even, staves));
    *cache = Cache {
        shared: Some(shared),
        rows,
        page: Some(page.clone()),
        job: None,
    };
    Some(page)
}

/// Strings, frets and fingers for each note of a part, and its tuning.
pub(super) fn places(
    p: &Project,
    part: &Part,
    bars: &[Vec<Slice>],
    first: u32,
    left: bool,
) -> (Vec<Option<Place>>, Option<&'static Tuning>) {
    let mut chords: Vec<Chord> = vec![];
    let mut count = 0;
    let mut lowest = u8::MAX;
    let second = 60. / p.bpm.max(1.);
    for (i, bar) in bars.iter().enumerate() {
        let start = p.meter.bar_start(first + i as u32);
        for s in bar {
            let time = |tick: i32| (start + tick as f32 / DIV as f32) * second;
            let notes: Vec<_> = s
                .notes
                .iter()
                .inspect(|n| count = count.max(n.id + 1))
                .filter(|n| n.start == s.at || i == 0 && s.at == 0)
                .map(|n| Struck {
                    id: n.id,
                    midi: n.midi,
                    until: time(n.end),
                })
                .collect();
            if !notes.is_empty() {
                lowest = notes.iter().map(|n| n.midi).fold(lowest, u8::min);
                chords.push(Chord {
                    time: time(s.at),
                    notes,
                });
            }
        }
    }
    let tuning = part.tuned(lowest);
    let player = Player::of(&part.instrument, tuning.map(|t| t.open), left);
    (
        player.map_or_else(Vec::new, |player| plan(player, &chords, count)),
        tuning,
    )
}

fn row(p: &Project, part: &Part, t: &Track, shared: &Shared, o: &Score) -> Row {
    let hits = part.clef == Clef::Percussion;
    let (first, last) = (shared.first, shared.last);
    let bars = measures(p, t, hits, first, last, o);
    let shift = part.shift(o.concert);
    let fifths: Vec<_> = (first..=last)
        .map(|n| {
            if hits {
                0
            } else {
                fifths(p.key_at(p.meter.bar_start(n)), shift)
            }
        })
        .collect();
    let mut staves = vec![];
    let mut tuning = None;
    let tab = !tunings(&part.instrument).is_empty() && part.view != View::Notes;
    let staff = |clef: Clef, bars: &[Vec<Slice>], hands: &[Option<Place>], below: bool| {
        let writer = Writer {
            part,
            clef,
            o,
            hands,
            below,
        };
        let engraved = bars
            .iter()
            .enumerate()
            .map(|(i, slices)| writer.bar(slices, fifths[i], ticks_at(p, first, i), i == 0))
            .collect();
        frame(clef, engraved, o.names)
    };
    if part.clef == Clef::Grand {
        for (left, bars) in split(&bars).into_iter().enumerate() {
            let left = left == 1;
            let hands = if o.fingers {
                places(p, part, &bars, first, left).0
            } else {
                vec![]
            };
            let clef = if left { Clef::Bass } else { Clef::Treble };
            staves.push(staff(clef, &bars, &hands, left));
        }
    } else {
        let diagrams = o.chords && part.instrument == "Guitar";
        let (hands, tuned) = if tab || o.fingers || diagrams {
            places(p, part, &bars, first, false)
        } else {
            (vec![], None)
        };
        if !tab || part.view == View::Both {
            let shown: &[_] = if o.fingers && !tab { &hands } else { &[] };
            staves.push(staff(part.clef, &bars, shown, false));
        }
        if tab && let Some(t) = tuned {
            tuning = (!matches!(t.name, "Standard" | "4 strings")).then_some(t.name);
            let alone = part.view == View::Tab;
            let engraved = bars
                .iter()
                .enumerate()
                .map(|(i, slices)| {
                    let beat = pulse(ticks_at(p, first, i));
                    tab_bar(slices, &hands, t.open.len(), alone, beat)
                })
                .collect();
            let mut staff = frame(part.clef, engraved, false);
            staff.strings = t.open.len();
            staff.top = staff.top.max(staff.height() + 2.);
            staff.bottom = staff.bottom.max(1.6);
            staves.push(staff);
        }
        if diagrams && let Some(t) = tuned {
            let flat = |i: usize| fifths[i] < 0;
            shapes(&mut staves[0], &bars, &hands, t.open.len(), flat);
            staves[0].open = t.open;
        }
    }
    Row {
        staves,
        tuning,
        fifths,
    }
}
/// Puts a diagram over a staff wherever a different chord is struck.
fn shapes(
    staff: &mut Staff,
    bars: &[Vec<Slice>],
    hands: &[Option<Place>],
    strings: usize,
    flat: impl Fn(usize) -> bool,
) {
    let mut last = vec![];
    let mut drawn: Vec<(Vec<Option<super::chords::Held>>, usize)> = vec![];
    let mut any = false;
    for (i, slices) in bars.iter().enumerate() {
        let bar = &mut staff.bars[i];
        for s in slices {
            // Loose notes are a melody. Chords are struck together.
            if s.notes.iter().filter(|n| n.start == s.at).count() < 3 {
                continue;
            }
            let mut on = vec![None; strings + 1];
            let mut notes = s.notes.clone();
            notes.sort_by_key(|n| n.start);
            for n in notes {
                if let Some(Some(p)) = hands.get(n.id) {
                    on[p.string as usize] = Some((n.midi, *p));
                }
            }
            let notes: Vec<_> = on.into_iter().flatten().collect();
            let Some(mut d) = Diagram::of(&notes, strings, flat(i)) else {
                continue;
            };
            if d.strings == last {
                continue;
            }
            last = d.strings.clone();
            // A riff goes round the same few shapes. Songbooks draw each one once
            // and then write its name.
            match drawn.iter_mut().find(|s| s.0 == d.strings) {
                Some(s) if i - s.1 < REMIND && !d.name.is_empty() => d.again = true,
                Some(s) => s.1 = i,
                None => drawn.push((d.strings.clone(), i)),
            }
            let grid = if d.again {
                0.
            } else {
                (strings - 1) as f32 / 2. * ACROSS + 1.
            };
            let name = d.name.chars().count() as f32 * 0.66 + 0.3;
            if bar.above.is_empty() && s.at > 0 {
                bar.above.push(Room {
                    tick: 0,
                    left: 0.,
                    right: 0.,
                });
            }
            bar.above.push(Room {
                tick: s.at,
                left: name.max(grid + if d.base > 1 && !d.again { 2. } else { 0. }),
                right: name.max(grid),
            });
            bar.chords.push((s.at, d));
            any = true;
        }
    }
    if any {
        staff.top += DIAGRAM;
    }
}
fn ticks_at(p: &Project, first: u32, i: usize) -> Signature {
    p.meter.signature_at(p.meter.bar_start(first + i as u32))
}

/// Shares notes between two hands, keeping close chords together.
pub(super) fn split(bars: &[Vec<Slice>]) -> [Vec<Vec<Slice>>; 2] {
    let mut hand = HashMap::<usize, bool>::new();
    for s in bars.iter().flatten() {
        let fresh: Vec<_> = s
            .notes
            .iter()
            .filter(|n| !hand.contains_key(&n.id))
            .collect();
        let (Some(low), Some(high)) = (fresh.first(), fresh.last()) else {
            continue;
        };
        let cut = if high.midi - low.midi <= 12 {
            let mean = fresh.iter().map(|n| f32::from(n.midi)).sum::<f32>() / fresh.len() as f32;
            if mean >= 60. { 0 } else { u8::MAX }
        } else {
            let gap = |w: &[&&Span]| {
                let middle = f32::from(w[0].midi) / 2. + f32::from(w[1].midi) / 2.;
                f32::from(w[1].midi - w[0].midi) - 0.4 * (middle - 60.).abs()
            };
            let refs: Vec<_> = fresh.iter().collect();
            refs.windows(2)
                .max_by(|a, b| gap(a).total_cmp(&gap(b)))
                .map_or(60, |w| w[1].midi)
        };
        for n in &fresh {
            hand.insert(n.id, n.midi < cut);
        }
    }
    [false, true].map(|left| {
        bars.iter()
            .map(|bar| {
                let mut out: Vec<Slice> = vec![];
                for s in bar {
                    let notes: Vec<_> = s
                        .notes
                        .iter()
                        .filter(|n| hand[&n.id] == left)
                        .copied()
                        .collect();
                    out.push(Slice { notes, ..s.clone() });
                }
                out
            })
            .collect()
    })
}

fn frame(clef: Clef, bars: Vec<Engraved>, names: bool) -> Staff {
    let mut top = 5.4_f32;
    let mut floor = 1_f32;
    let mut rows = 0;
    for m in bars.iter().flat_map(|b| &b.marks) {
        let (a, b) = match &m.ink {
            Ink::Glyph(ch) => {
                let h = tall(*ch);
                (m.y - h, m.y + h)
            }
            Ink::Beam(b) => {
                let tips = b.from.min(b.to)..b.from.max(b.to);
                let extra = if b.count.is_some() { 1.5 } else { 0. };
                (
                    tips.start - if b.dir < 0. { extra } else { 0. },
                    tips.end + if b.dir > 0. { extra } else { 0. },
                )
            }
            Ink::Line { y, .. } => (m.y.min(*y), m.y.max(*y)),
            Ink::Tie { bend, .. } => (m.y + bend.min(0.), m.y + bend.max(0.)),
            Ink::Name(row, _) => {
                rows = rows.max(row + 1);
                continue;
            }
            Ink::Silence => continue,
            _ => (m.y - 0.6, m.y + 0.6),
        };
        top = top.max(-a);
        floor = floor.max(b);
    }
    Staff {
        clef,
        strings: 0,
        open: &[],
        top: top + 1.1,
        bottom: floor + 1.1 + if names { rows as f32 * 1.35 } else { 0. },
        floor: floor + 1.,
        bars,
    }
}
/// Half the height of a sign.
fn tall(ch: char) -> f32 {
    match ch as u32 {
        0xe0a2..=0xe0a9 => 0.5,
        0xe240..=0xe247 => 1.63,
        0xe4e3 | 0xe4e4 => 0.3,
        _ => 1.4,
    }
}
fn wide(ch: char) -> f32 {
    match ch as u32 {
        0xe0a2 => 1.69,
        0xe0a3..=0xe0a9 => 1.18,
        0xe240..=0xe247 => 1.1,
        0xe260 => 0.9,
        0xe261 => 0.67,
        0xe262 => 1.,
        0xe4e7 => 1.28,
        0xe4e8 => 1.45,
        _ => 1.1,
    }
}

const FLAT: char = '\u{e260}';
const NATURAL: char = '\u{e261}';
const SHARP: char = '\u{e262}';

fn levels(duration: i32) -> u8 {
    match duration {
        8 | 12 | 18 => 1,
        4 | 6 | 9 => 2,
        2 | 3 => 3,
        _ => 0,
    }
}
fn rest(duration: i32) -> (char, f32) {
    match value(duration).0 {
        "whole" => ('\u{e4e3}', -2.75),
        "half" => ('\u{e4e4}', -2.25),
        "quarter" => ('\u{e4e5}', -2.),
        "eighth" => ('\u{e4e6}', -2.),
        "16th" => ('\u{e4e7}', -2.),
        _ => ('\u{e4e8}', -2.),
    }
}

/// Neighbouring short notes within a beat, joined by a beam.
fn beams(slices: &[Slice], beat: i32) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![];
    let mut i = 0;
    while i < slices.len() {
        let same = |s: &Slice| {
            !s.notes.is_empty() && levels(s.duration) > 0 && s.at / beat == slices[i].at / beat
        };
        let n = slices[i..].iter().take_while(|s| same(s)).count();
        if n > 1 {
            out.push(i..i + n);
        }
        i += n.max(1);
    }
    out
}
/// Beats written in thirds, as slice ranges.
pub(super) fn triplets(slices: &[Slice]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = vec![];
    for (i, s) in slices.iter().enumerate() {
        if !third(s.duration) {
            continue;
        }
        match out.last_mut() {
            Some(r) if r.end == i && slices[r.start].at / DIV == s.at / DIV => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

struct Writer<'a> {
    part: &'a Part,
    clef: Clef,
    o: &'a Score,
    hands: &'a [Option<Place>],
    /// Fingers go under a left hand.
    below: bool,
}
struct Shape {
    pitches: Vec<Pitch>,
    heights: Vec<i32>,
    down: bool,
}
impl Writer<'_> {
    fn bar(&self, slices: &[Slice], f: i32, sig: Signature, first: bool) -> Engraved {
        let mut e = Engraved::default();
        let drums = self.clef == Clef::Percussion;
        let len = ticks(sig);
        if let [only] = slices
            && only.notes.is_empty()
        {
            e.marks.push(Mark {
                tick: 0,
                dx: 0.,
                y: -2.75,
                ink: Ink::Silence,
            });
            e.room.push(Room {
                tick: 0,
                left: 0.,
                right: 0.,
            });
            return e;
        }
        let bottom = self.clef.info().3;
        let mut shapes: Vec<Shape> = slices
            .iter()
            .map(|s| {
                let pitches: Vec<_> = s
                    .notes
                    .iter()
                    .map(|n| Pitch::new(n.midi, self.part, self.o.concert, f))
                    .collect();
                let heights: Vec<_> = pitches.iter().map(|p| p.index - bottom).collect();
                let low = heights.iter().min().copied().unwrap_or(0);
                let high = heights.iter().max().copied().unwrap_or(0);
                Shape {
                    pitches,
                    heights,
                    down: !drums && low + high >= 8,
                }
            })
            .collect();
        let groups = beams(slices, pulse(sig));
        let mut beamed = vec![false; slices.len()];
        let thirds = triplets(slices);
        for g in &groups {
            let all = || g.clone().flat_map(|i| shapes[i].heights.iter().copied());
            let (low, high) = (all().min().unwrap(), all().max().unwrap());
            let down = !drums && low + high >= 8;
            let dir = if down { 1. } else { -1. };
            let stem = |i: usize| {
                let h = &shapes[i].heights;
                let (near, far) = if down {
                    (h.iter().min(), h.iter().max())
                } else {
                    (h.iter().max(), h.iter().min())
                };
                (-0.5 * *near.unwrap() as f32, -0.5 * *far.unwrap() as f32)
            };
            let (a, b) = (stem(g.start).0, stem(g.end - 1).0);
            let lean = ((b - a) * 0.5).clamp(-0.9, 0.9);
            let (t0, t1) = (slices[g.start].at, slices[g.end - 1].at);
            // Every stem keeps a readable length under the slanted beam.
            let need = g
                .clone()
                .map(|i| {
                    let along = lean * (slices[i].at - t0) as f32 / (t1 - t0) as f32;
                    let long = 2.9 + 0.6 * f32::from(levels(slices[i].duration).max(1) - 1);
                    (stem(i).0 + dir * long - along) * dir
                })
                .fold(-2. * dir, |m: f32, v| m.max(v));
            let from = need * dir;
            let whole = thirds.iter().find(|r| r.start == g.start && r.end == g.end);
            e.marks.push(Mark {
                tick: t0,
                dx: 0.,
                y: from,
                ink: Ink::Beam(Box::new(Beam {
                    stems: g
                        .clone()
                        .map(|i| Stem {
                            tick: slices[i].at,
                            y: stem(i).1,
                            levels: levels(slices[i].duration),
                        })
                        .collect(),
                    dx: -dir * 0.54,
                    dir,
                    from,
                    to: from + lean,
                    count: whole.map(|r| tuplet(&slices[r.clone()])),
                })),
            });
            for i in g.clone() {
                beamed[i] = true;
                shapes[i].down = down;
            }
        }
        let mut alterations = HashMap::new();
        for (i, s) in slices.iter().enumerate() {
            let mut room = Room {
                tick: s.at,
                left: HEAD,
                right: HEAD,
            };
            if s.notes.is_empty() {
                let (ch, y) = rest(s.duration);
                room.left = wide(ch) / 2.;
                room.right = room.left;
                e.marks.push(Mark {
                    tick: s.at,
                    dx: 0.,
                    y,
                    ink: Ink::Glyph(ch),
                });
                if value(s.duration).1 {
                    e.dot(s.at, room.right + 0.45, -2.5);
                    room.right += 0.65;
                }
            } else {
                self.chord(
                    &mut e,
                    s,
                    &shapes[i],
                    beamed[i],
                    f,
                    len,
                    first,
                    &mut alterations,
                    &mut room,
                );
            }
            e.room.push(room);
        }
        for r in thirds {
            if groups.contains(&r) {
                continue;
            }
            // A bracket shows which notes and rests share the beat.
            let top = shapes[r.clone()]
                .iter()
                .zip(&slices[r.clone()])
                .flat_map(|(shape, s)| {
                    let long = if s.notes.is_empty() || shape.down {
                        0.
                    } else {
                        3.5
                    };
                    shape.heights.iter().map(move |h| *h as f32 * 0.5 + long)
                })
                .fold(4_f32, f32::max);
            let y = -top - 1.1;
            let (a, b) = (slices[r.start].at, slices[r.end - 1].at);
            for (tick, dx, tick2, dx2, y2) in [
                (a, -HEAD, b, HEAD + 0.6, y),
                (a, -HEAD, a, -HEAD, y + 0.6),
                (b, HEAD + 0.6, b, HEAD + 0.6, y + 0.6),
            ] {
                e.marks.push(Mark {
                    tick,
                    dx,
                    y,
                    ink: Ink::Line {
                        tick: tick2,
                        dx: dx2,
                        y: y2,
                        width: 0.1,
                    },
                });
            }
            e.marks.push(Mark {
                tick: (a + b) / 2,
                dx: 0.3,
                y: y - 0.75,
                ink: Ink::Text {
                    text: tuplet(&slices[r]).into(),
                    size: 1.4,
                    soft: false,
                },
            });
        }
        e
    }

    #[allow(clippy::too_many_arguments)]
    fn chord(
        &self,
        e: &mut Engraved,
        s: &Slice,
        shape: &Shape,
        beamed: bool,
        f: i32,
        len: i32,
        first: bool,
        alterations: &mut HashMap<i32, i32>,
        room: &mut Room,
    ) {
        let drums = self.clef == Clef::Percussion;
        let (kind, dotted) = value(s.duration);
        let down = shape.down;
        let dir = if down { 1. } else { -1. };
        let h = &shape.heights;
        let n = h.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|i| h[*i]);
        let (low, high) = (h[order[0]], h[order[n - 1]]);
        let y = |h: i32| -0.5 * h as f32;
        let mark = |dx: f32, y: f32, ink: Ink| Mark {
            tick: s.at,
            dx,
            y,
            ink,
        };
        // Neighbours on a stem go on opposite sides of it, the higher one right.
        let mut aside = vec![0.; n];
        let mut last: Option<i32> = None;
        let walk: Vec<usize> = if down {
            order.iter().rev().copied().collect()
        } else {
            order.clone()
        };
        for &i in &walk {
            let close = last.is_some_and(|l| (l - h[i]).abs() <= 1);
            if close {
                aside[i] = dir * -1.08;
            }
            last = if close { None } else { Some(h[i]) };
        }
        let (left, right) = aside
            .iter()
            .fold((0_f32, 0_f32), |(a, b), v| (a.min(*v), b.max(*v)));
        for line in (low..=-2).chain(10..=high).filter(|l| l % 2 == 0) {
            let ink = Ink::Line {
                tick: s.at,
                dx: right + 0.95,
                y: y(line),
                width: 0.14,
            };
            e.marks.push(mark(left - 0.95, y(line), ink));
        }
        // Accidentals share a column when they are far enough apart.
        let mut columns: Vec<(f32, Vec<f32>)> = vec![];
        let mut signs = vec![];
        for i in 0..n {
            let note = &s.notes[i];
            let pitch = shape.pitches[i];
            if note.start < s.at && (s.at != 0 || !first) {
                continue;
            }
            let now = alterations
                .entry(pitch.index)
                .or_insert_with(|| key_alter(pitch.index, f));
            if *now != pitch.alter {
                *now = pitch.alter;
                signs.push((y(h[i]), pitch.alter));
            }
        }
        signs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut zigzag = std::collections::VecDeque::from(signs);
        let mut placed = vec![];
        let mut front = true;
        while let Some((sy, alter)) = if front {
            zigzag.pop_front()
        } else {
            zigzag.pop_back()
        } {
            front = !front;
            let ch = match alter {
                -1 => FLAT,
                1 => SHARP,
                _ => NATURAL,
            };
            let free = |c: &(f32, Vec<f32>)| c.1.iter().all(|o| (o - sy).abs() >= 2.9);
            let k = columns.iter().position(free).unwrap_or(columns.len());
            if k == columns.len() {
                columns.push((0., vec![]));
            }
            columns[k].0 = columns[k].0.max(wide(ch));
            columns[k].1.push(sy);
            placed.push((k, sy, ch));
        }
        room.left = HEAD - left;
        let mut edge = left - HEAD - 0.2;
        let centers: Vec<f32> = columns
            .iter()
            .map(|c| {
                let x = edge - c.0 / 2.;
                edge -= c.0 + 0.12;
                x
            })
            .collect();
        for (k, sy, ch) in placed {
            let dy = if ch == FLAT { -0.52 } else { 0. };
            e.marks.push(mark(centers[k], sy + dy, Ink::Glyph(ch)));
        }
        if !columns.is_empty() {
            room.left = -edge - 0.12;
        }
        room.right = right + HEAD;
        let mut dots: Vec<i32> = vec![];
        let next = s.at + s.duration;
        for (rank, &i) in order.iter().enumerate() {
            let note = &s.notes[i];
            let head = if drums && cymbal(note.midi) {
                '\u{e0a9}'
            } else {
                match kind {
                    "whole" => '\u{e0a2}',
                    "half" => '\u{e0a3}',
                    _ => '\u{e0a4}',
                }
            };
            e.marks.push(mark(aside[i], y(h[i]), Ink::Glyph(head)));
            if dotted {
                // Dots sit in spaces, never on lines.
                let space = if h[i] % 2 == 0 { h[i] + 1 } else { h[i] };
                if !dots.contains(&space) {
                    dots.push(space);
                }
            }
            if note.end > next {
                // Ties curve away from the stem, and apart within a chord.
                let up = if n == 1 || rank * 2 + 1 == n {
                    down
                } else {
                    rank * 2 >= n
                };
                let bend = if up { -1. } else { 1. };
                e.marks.push(mark(
                    aside[i] + 0.45,
                    y(h[i]) + bend * 0.55,
                    Ink::Tie {
                        tick: next.min(len),
                        bend: bend * 0.75,
                    },
                ));
            }
        }
        for space in dots {
            e.dot(s.at, right + HEAD + 0.42, y(space));
            room.right = right + HEAD + 0.62;
        }
        let mut top = y(high) - 0.6;
        let mut under = y(low) + 0.6;
        if kind != "whole" && !beamed {
            let long = 3.5 + 0.5 * f32::from(levels(s.duration).max(1) - 1) * 0.5;
            // A stem always reaches the middle of the staff.
            let tip = if down {
                (y(low) + long).max(-2.)
            } else {
                (y(high) - long).min(-2.)
            };
            let sx = -dir * 0.54;
            let ink = Ink::Line {
                tick: s.at,
                dx: sx,
                y: tip,
                width: 0.125,
            };
            e.marks
                .push(mark(sx, if down { y(high) } else { y(low) }, ink));
            if down {
                under = tip;
            } else {
                top = tip;
            }
            if levels(s.duration) > 0 {
                let flag = [0xe240, 0xe242, 0xe244][levels(s.duration) as usize - 1];
                let ch = char::from_u32(flag + u32::from(down)).unwrap();
                e.marks
                    .push(mark(sx + 0.52, tip - dir * 1.6, Ink::Glyph(ch)));
                room.right = room.right.max(sx + 1.08);
            }
        } else if beamed {
            if down {
                under = y(low) + 4.4;
            } else {
                top = y(high) - 4.4;
            }
        }
        if drums && s.notes.iter().any(|n| n.midi == OPEN_HAT) {
            e.marks.push(mark(0., top - 0.8, Ink::Ring));
            top -= 1.4;
        }
        self.fingers(e, s, &order, first, top, under, room);
        if self.o.names {
            let mut row = 0;
            for &i in order.iter().rev() {
                let note = &s.notes[i];
                if note.start < s.at && (s.at != 0 || !first) {
                    continue;
                }
                let text = if drums {
                    match drum_name(note.midi) {
                        "" => note.midi.to_string(),
                        name => name.into(),
                    }
                } else {
                    shape.pitches[i].label(self.part.octaves())
                };
                let half = text.chars().count() as f32 * 0.33;
                room.left = room.left.max(half);
                room.right = room.right.max(half);
                e.marks.push(mark(0., 0., Ink::Name(row, text)));
                row += 1;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fingers(
        &self,
        e: &mut Engraved,
        s: &Slice,
        order: &[usize],
        first: bool,
        top: f32,
        under: f32,
        room: &mut Room,
    ) {
        if !self.o.fingers || self.clef == Clef::Percussion {
            return;
        }
        let keys = self.part.instrument.starts_with("Piano");
        let mut texts: Vec<(String, f32)> = vec![];
        for &i in order {
            let note = &s.notes[i];
            if note.start < s.at && (s.at != 0 || !first) {
                continue;
            }
            if let Some(Some(place)) = self.hands.get(note.id) {
                texts.push((place.finger.to_string(), 1.25));
                if !keys && place.string > 0 {
                    let string = ["I", "II", "III", "IV"][(place.string as usize - 1).min(3)];
                    texts.push((string.into(), 1.));
                }
            } else if let Some(valves) = brass(&self.part.instrument, note.midi) {
                texts.push((valves.into(), 1.15));
            }
        }
        // The highest note's finger is always on top.
        if self.below {
            texts.reverse();
        }
        let brassy = brass(&self.part.instrument, 58).is_some();
        let (mut y, step) = if self.below || brassy {
            (under.max(0.) + 0.9, 1.25)
        } else {
            (top.min(-4.) - 0.7, -1.25)
        };
        for (text, size) in texts {
            let half = text.chars().count() as f32 * 0.3 * size;
            room.left = room.left.max(half);
            room.right = room.right.max(half);
            let soft = size == 1.;
            e.marks.push(Mark {
                tick: s.at,
                dx: 0.,
                y,
                ink: Ink::Text { text, size, soft },
            });
            y += step;
        }
    }
}
impl Engraved {
    fn dot(&mut self, tick: i32, dx: f32, y: f32) {
        self.marks.push(Mark {
            tick,
            dx,
            y,
            ink: Ink::Dot,
        });
    }
}
pub(super) fn tuplet(slices: &[Slice]) -> &'static str {
    if slices.iter().all(|s| s.duration == 4) {
        "6"
    } else {
        "3"
    }
}

/// Fret numbers on strings. Alone, a tab staff also carries the rhythm.
fn tab_bar(
    slices: &[Slice],
    hands: &[Option<Place>],
    strings: usize,
    alone: bool,
    beat: i32,
) -> Engraved {
    let mut e = Engraved::default();
    let height = (strings - 1) as f32 * STRING;
    let (base, tip) = (0.9, 3.6);
    let groups = if alone { beams(slices, beat) } else { vec![] };
    let thirds = triplets(slices);
    for g in &groups {
        e.marks.push(Mark {
            tick: slices[g.start].at,
            dx: 0.,
            y: tip,
            ink: Ink::Beam(Box::new(Beam {
                stems: slices[g.clone()]
                    .iter()
                    .map(|s| Stem {
                        tick: s.at,
                        y: base,
                        levels: levels(s.duration),
                    })
                    .collect(),
                dx: 0.,
                dir: 1.,
                from: tip,
                to: tip,
                count: thirds.contains(g).then(|| tuplet(&slices[g.clone()])),
            })),
        });
    }
    if let [only] = slices
        && only.notes.is_empty()
    {
        if alone {
            e.marks.push(Mark {
                tick: 0,
                dx: 0.,
                y: -height / 2.,
                ink: Ink::Silence,
            });
        }
        e.room.push(Room {
            tick: 0,
            left: 0.,
            right: 0.,
        });
        return e;
    }
    for (i, s) in slices.iter().enumerate() {
        let mut room = Room {
            tick: s.at,
            left: 0.1,
            right: 0.1,
        };
        let mut mark = |dx: f32, y: f32, ink: Ink| {
            e.marks.push(Mark {
                tick: s.at,
                dx,
                y,
                ink,
            })
        };
        let (_, dotted) = value(s.duration);
        if s.notes.is_empty() {
            if alone {
                let (ch, _) = rest(s.duration);
                mark(0., -height / 2., Ink::Glyph(ch));
                room.left = wide(ch) / 2.;
                room.right = room.left;
                if dotted {
                    mark(room.right + 0.45, -height / 2. - 0.5, Ink::Dot);
                    room.right += 0.65;
                }
            }
        } else {
            // What rings on is written again at a barline, and under every stem
            // that would otherwise stand alone.
            let quiet = s.notes.iter().all(|n| n.start < s.at);
            let again = s.at == 0 || alone && quiet;
            let on = |n: &Span| hands.get(n.id).copied().flatten();
            for n in s.notes.iter().filter(|n| again || n.start >= s.at) {
                // A string only sounds the last thing played on it.
                let over = |o: &Span| {
                    o.start > n.start && on(o).map(|p| p.string) == on(n).map(|p| p.string)
                };
                if let Some(place) = on(n)
                    && !s.notes.iter().any(over)
                {
                    let held = n.start < s.at;
                    let text = if held {
                        format!("({})", place.fret)
                    } else {
                        place.fret.to_string()
                    };
                    let half = fret_width(&text) / 2. + 0.05;
                    room.left = room.left.max(half);
                    room.right = room.right.max(half);
                    let y = -((strings - place.string as usize) as f32) * STRING;
                    mark(0., y, Ink::Fret { text, held });
                }
            }
            if alone {
                let count = levels(s.duration);
                let beamed = groups.iter().any(|g| g.contains(&i));
                if !beamed && value(s.duration).0 != "whole" {
                    // Half notes have half a stem.
                    let half = value(s.duration).0 == "half";
                    let ink = Ink::Line {
                        tick: s.at,
                        dx: 0.,
                        y: tip,
                        width: 0.125,
                    };
                    mark(0., if half { (base + tip) / 2. } else { base }, ink);
                    if count > 0 {
                        let ch = [0xe241, 0xe243, 0xe245][count as usize - 1];
                        let ch = char::from_u32(ch).unwrap();
                        mark(0.55, tip - 1.6, Ink::Glyph(ch));
                        room.right = room.right.max(1.2);
                    }
                }
                if dotted {
                    mark(0.5, tip - 0.2, Ink::Dot);
                    room.right = room.right.max(0.8);
                }
            }
        }
        e.room.push(room);
    }
    for r in thirds.iter().filter(|r| alone && !groups.contains(r)) {
        let (a, b) = (slices[r.start].at, slices[r.end - 1].at);
        e.marks.push(Mark {
            tick: (a + b) / 2,
            dx: 0.3,
            y: tip + 1.,
            ink: Ink::Text {
                text: tuplet(&slices[r.clone()]).into(),
                size: 1.4,
                soft: false,
            },
        });
    }
    e
}

/// Puts every moment as close as its notes allow, and no closer.
/// Gives every moment its place. With `even` a beat is as wide everywhere, else
/// notes take the room that reads best.
pub(super) fn space(p: &Project, first: u32, last: u32, even: bool, rows: Vec<Arc<Row>>) -> Page {
    let natural = |ticks: i32| 1. + 1.3 * (ticks as f32 / 6.).powf(0.6);
    let mut bars: Vec<Bar> = vec![];
    let mut x = 0.;
    let staves: Vec<&Staff> = rows.iter().flat_map(|r| &r.staves).collect();
    // Where the first note of each bar stands, and the room each tick needs.
    let mut leads: Vec<f32> = vec![];
    let mut tick_width = 0.12_f32;
    let mut open: Vec<(i32, f32)> = vec![];
    for (i, number) in (first..=last).enumerate() {
        let beat = p.meter.bar_start(number);
        let sig = p.meter.signature_at(beat);
        let len = ticks(sig);
        let change = bars
            .last()
            .is_some_and(|b| b.sig != sig || p.key_at(b.beat) != p.key_at(beat));
        let mut ticks: Vec<i32> = vec![0];
        ticks.extend(
            staves
                .iter()
                .flat_map(|s| s.bars[i].room.iter().map(|r| r.tick)),
        );
        ticks.sort_unstable();
        ticks.dedup();
        let rooms: Vec<&[Room]> = staves
            .iter()
            .flat_map(|s| [&s.bars[i].room[..], &s.bars[i].above[..]])
            .filter(|r| !r.is_empty())
            .collect();
        let reach = rooms
            .iter()
            .map(|r| &r[0])
            .map(|r| r.left)
            .fold(0., f32::max);
        let most = rows
            .iter()
            .map(|r| {
                r.fifths[i]
                    .abs()
                    .max(if i > 0 { r.fifths[i - 1].abs() } else { 0 })
            })
            .max()
            .unwrap_or(0);
        let signs = if change { 3.6 + most as f32 } else { 0. };
        let mut columns: Vec<(i32, f32)> = Vec::with_capacity(ticks.len());
        let mut cursors = vec![0_usize; rooms.len()];
        for (k, &tick) in ticks.iter().enumerate() {
            let mut at = if k == 0 {
                signs + 0.75 + reach
            } else {
                columns[k - 1].1 + natural(tick - ticks[k - 1])
            };
            for (room, cursor) in rooms.iter().zip(&mut cursors) {
                if k > 0 && room.get(*cursor + 1).is_some_and(|r| r.tick == tick) {
                    let before = &room[*cursor];
                    let from = columns[ticks.partition_point(|t| *t < before.tick)].1;
                    *cursor += 1;
                    at = at.max(from + before.right + room[*cursor].left + GAP);
                }
            }
            columns.push((tick, at));
        }
        let last = columns[columns.len() - 1];
        let mut right = (last.1 + natural(len - last.0)).max(8.);
        for room in &rooms {
            if let Some(r) = room.last() {
                let from = columns[ticks.partition_point(|t| *t < r.tick)].1;
                right = right.max(from + r.right + 0.5);
            }
        }
        let lead = signs + 0.75 + reach;
        if even {
            // What the end of the bar before needs up to this first note.
            for (ticks, width) in open.drain(..) {
                tick_width = tick_width.max((width + lead) / ticks as f32);
            }
            for room in &rooms {
                for w in room.windows(2) {
                    let clear = w[0].right + w[1].left + GAP;
                    tick_width = tick_width.max(clear / (w[1].tick - w[0].tick) as f32);
                }
                let end = &room[room.len() - 1];
                open.push(((len - end.tick).max(1), end.right + 0.5));
            }
            leads.push(lead);
        }
        for c in &mut columns {
            c.1 += x;
        }
        bars.push(Bar {
            number,
            beat,
            len,
            sig,
            change,
            left: x,
            right: x + right,
            signs,
            columns,
        });
        x += right;
    }
    if even && !bars.is_empty() {
        for (ticks, width) in open {
            tick_width = tick_width.max(width / ticks as f32);
        }
        // One straight line from time to place, for the notes and the marker.
        let origin = leads[0] - bars[0].beat * DIV as f32 * tick_width;
        let at = |beat: f32, tick: i32| origin + (beat * DIV as f32 + tick as f32) * tick_width;
        let ends: Vec<f32> = (0..bars.len())
            .map(|i| match bars.get(i + 1) {
                Some(next) => at(next.beat, 0) - leads[i + 1],
                None => at(bars[i].beat, bars[i].len),
            })
            .collect();
        for (i, bar) in bars.iter_mut().enumerate() {
            bar.left = at(bar.beat, 0) - leads[i];
            bar.right = ends[i];
            for c in &mut bar.columns {
                c.1 = at(bar.beat, c.0);
            }
        }
        x = ends[ends.len() - 1];
    }
    Page {
        bars,
        rows,
        width: x + 1.5,
    }
}

#[cfg(test)]
mod tests {
    use super::super::follow::Turner;
    use super::*;

    fn song() -> Project {
        let mut p = Project::demo();
        p.bpm = 158.;
        p.key = "E minor".into();
        p.tracks.truncate(1);
        let base = p.tracks[0].clone();
        p.tracks = (0..6)
            .map(|i| {
                let mut t = base.clone();
                t.id = Default::default();
                let mut c = Clip::new("Riff", 0., 160.);
                for k in 0..640 {
                    // Dense, sparse and silent bars, with sharps and seconds.
                    let on = match (k / 16) % 4 {
                        0 => k % (i + 1) == 0,
                        1 => k % 8 == 0,
                        2 => k % 3 == 0,
                        _ => i == 0,
                    };
                    if on {
                        let pitch = 52 + ((k * 7 + i * 5) % 24) as u8;
                        c.add(pitch, k as f32 / 4., 0.25, 0.8);
                        c.add(pitch + 1, k as f32 / 4., 0.25, 0.8);
                    }
                }
                t.clips = vec![c].into();
                t
            })
            .collect();
        p
    }
    fn laid(p: &Project, o: &mut Score) -> Arc<Page> {
        o.sync(p);
        page(p, o, o.first, o.last).expect("short songs lay out at once")
    }

    #[test]
    fn nothing_touches_its_neighbour() {
        let p = song();
        let mut o = Score::new(&p);
        for names in [false, true] {
            o.names = names;
            let page = laid(&p, &mut o);
            for (i, bar) in page.bars.iter().enumerate() {
                for staff in page.rows.iter().flat_map(|r| &r.staves) {
                    let room = &staff.bars[i].room;
                    assert!(bar.at(0) - room[0].left > bar.left + 0.5);
                    for w in room.windows(2) {
                        let clear = bar.at(w[1].tick) - w[1].left - bar.at(w[0].tick) - w[0].right;
                        assert!(clear > GAP - 0.01, "bar {i}: {clear}");
                    }
                }
            }
        }
    }

    /// Every beat is as wide, notes stay apart and nothing speeds up on screen.
    #[test]
    fn even_timing_moves_at_one_speed_and_lands_on_every_note() {
        for mut p in [song(), Project::demo()] {
            p.set_meter(3, Some(Signature::new(3, 4))).unwrap();
            p.set_meter(4, Some(Signature::new(7, 8))).unwrap();
            let mut o = Score::new(&p);
            o.even = true;
            let page = laid(&p, &mut o);
            for (i, bar) in page.bars.iter().enumerate() {
                assert!(bar.left < bar.start() && bar.start() < bar.right);
                for staff in page.rows.iter().flat_map(|r| &r.staves) {
                    for w in staff.bars[i].room.windows(2) {
                        let clear = bar.at(w[1].tick) - w[1].left - bar.at(w[0].tick) - w[0].right;
                        assert!(clear > GAP - 0.02, "bar {i}: {clear}");
                    }
                }
            }
            for (beat, x) in onsets(&page) {
                assert!((page.marker(beat) - x).abs() < 0.02);
            }
            let step = p.bpm / 60. / 60.;
            let end = page.bars[page.bars.len() - 1].beat;
            let average = (page.marker(end) - page.marker(0.)) / end * step;
            let frames = (end / step) as usize;
            let mut shown = f32::NEG_INFINITY;
            for i in 0..frames - 1 {
                let beat = i as f32 * step;
                let moved = page.marker(beat + step) - page.marker(beat);
                assert!((moved / average - 1.).abs() < 0.01, "{moved} {average}");
                // On screen it moves ahead, then stands still while the page slides.
                let now = page.marker(beat) - page.slide(beat, 60.);
                assert!(now > shown - 0.01);
                shown = now;
            }
        }
    }

    /// Every note's beat and place, and the ends of the bars.
    fn onsets(page: &Page) -> Vec<(f32, f32)> {
        (0..page.bars.len())
            .flat_map(|i| {
                let beat = page.bars[i].beat;
                page.path(i)
                    .map(move |(t, x)| (beat + t as f32 / DIV as f32, x))
            })
            .collect()
    }

    #[test]
    fn the_marker_meets_every_note_and_never_goes_back() {
        let mut p = song();
        for changes in [false, true] {
            if changes {
                for b in 0..20 {
                    let n = if b % 2 == 0 { 5 } else { 7 };
                    let sig = crate::model::Signature::new(n, 8);
                    p.set_meter(b * 2 + 2, Some(sig)).unwrap();
                }
            }
            let page = laid(&p, &mut Score::new(&p));
            for (beat, x) in onsets(&page) {
                assert!((page.marker(beat) - x).abs() < 0.02, "{beat}");
            }
            // 60 frames a second at 158 BPM.
            let step = 158. / 60. / 60.;
            let xs: Vec<_> = (0..3600).map(|i| page.marker(i as f32 * step)).collect();
            let paces: Vec<_> = xs.windows(2).map(|w| w[1] - w[0]).collect();
            assert!(paces.iter().all(|d| *d > 0.), "only forward");
            // Compare the hardest change of speed with straight lines between notes.
            let usual = xs[xs.len() - 1] / xs.len() as f32;
            let jolt = |xs: &[f32]| {
                xs.windows(3)
                    .map(|w| (w[2] - 2. * w[1] + w[0]).abs() / usual)
                    .fold(0., f32::max)
            };
            let straight: Vec<_> = (0..3600).map(|i| page.at(i as f32 * step)).collect();
            assert!(
                jolt(&xs) < 0.7 * jolt(&straight),
                "gentler than straight lines"
            );
        }
        // A click lands on the beat that was clicked.
        let page = laid(&p, &mut Score::new(&p));
        for beat in [0., 3.25, 17., 40.5, 99.75] {
            assert!((page.beat(page.at(beat)) - beat).abs() < 0.02, "{beat}");
        }
    }

    #[test]
    fn the_page_stays_still_until_the_next_bar_needs_room() {
        let p = song();
        let page = laid(&p, &mut Score::new(&p));
        let step = 158. / 60. / 60.;
        // The narrow view is smaller than the widest bars.
        for view in [90., 30.] {
            let mut turner = Turner::default();
            turner.place(1, 0.);
            let (mut turns, mut moving) = (0, 0);
            for i in 0..3600 {
                let beat = i as f32 * step;
                let target = page.still(beat, view, turner.rest());
                let before = turner.rest();
                let scroll = turner.go(1, target, view, f64::from(i) / 60.);
                turns += usize::from(turner.rest() != before);
                let still = (scroll - turner.rest()).abs() < 1e-3;
                moving = if still { 0 } else { moving + 1 };
                assert!(moving < 20, "turns are short");
                let x = page.marker(beat) - scroll;
                assert!((0. ..=view).contains(&x), "{x} in view at {beat}");
                if still {
                    let number = page.bars.partition_point(|b| b.beat <= beat) - 1;
                    let bar = &page.bars[number];
                    if bar.right - bar.left < view - 2. {
                        assert!(bar.left >= scroll - 0.3 && bar.right <= scroll + view + 0.3);
                    }
                }
            }
            let distance = page.marker(3600. * step);
            assert!(
                turns > 3 && (turns as f32) < distance / (view * 0.4),
                "{turns}"
            );
        }
    }

    #[test]
    fn seeks_and_loops_turn_the_page_both_ways() {
        let p = song();
        let page = laid(&p, &mut Score::new(&p));
        let view = 90.;
        let mut now = 0.;
        for beat in [60., 4., 100., 99., 0.] {
            now = page.still(beat, view, now);
            let x = page.marker(beat) - now;
            assert!((0. ..=view).contains(&x), "{beat}");
            // It rests there.
            assert_eq!(page.still(beat, view, now), now);
        }
        // A loop that is already in view never moves the page.
        let start = page.still(40., view, 0.);
        let bars = page.bars.iter().filter(|b| b.beat >= 40.);
        let inside: Vec<_> = bars.take_while(|b| b.right <= start + view).collect();
        assert!(!inside.is_empty());
        for bar in inside.iter().chain(inside.iter().rev()) {
            assert_eq!(page.still(bar.beat + 0.5, view, start), start);
        }
        // Another stretch of bars appears at once, without sliding there.
        let mut turner = Turner::default();
        turner.place(1, 300.);
        assert_eq!(turner.go(65, 0., view, 5.), 0.);
        assert_eq!(turner.go(65, 40., view, 6.), 0.);
        assert_eq!(turner.go(65, 40., view, 7.), 40.);
    }

    #[test]
    fn diagrams_show_each_new_chord_and_never_overlap() {
        let mut p = song();
        p.tracks.truncate(1);
        p.tracks[0].sound = Sound::Pluck;
        let mut c = Clip::new("Strum", 0., 16.);
        let shapes: [&[u8]; 2] = [&[40, 47, 52, 55, 59, 64], &[48, 52, 55, 60, 64]];
        for k in 0..32 {
            // Twice each, then a melody that needs no diagram.
            for &n in shapes[k / 2 % 2] {
                c.add(n, k as f32 / 4., 0.25, 0.8);
            }
            c.add(64 + (k % 5) as u8, 8. + k as f32 / 4., 0.25, 0.8);
        }
        p.tracks[0].clips = vec![c].into();
        let mut o = Score::new(&p);
        let plain = laid(&p, &mut o);
        o.chords = true;
        let page = laid(&p, &mut o);
        assert!(
            plain.rows[0].staves[0]
                .bars
                .iter()
                .all(|b| b.chords.is_empty())
        );
        let staff = &page.rows[0].staves[0];
        assert!(staff.top > plain.rows[0].staves[0].top + 8.);
        let mut names = vec![];
        let mut full = 0;
        let mut last = f32::NEG_INFINITY;
        for (i, bar) in page.bars.iter().enumerate() {
            for (tick, d) in staff.chords(i) {
                let x = bar.at(*tick);
                let half = if d.again { 0.9 } else { 4.4 };
                assert!(x - half > last, "{last} then {x}");
                last = x + half;
                names.push(d.name.clone());
                full += usize::from(!d.again);
            }
        }
        assert_eq!(names, ["Em", "C"].repeat(8));
        // Both shapes are drawn once, and their names say the rest.
        assert_eq!(full, 2);
    }

    #[test]
    fn a_held_chord_keeps_its_frets_in_tab() {
        let ring = |start, end| Span {
            start,
            end,
            midi: 40,
            id: 0,
        };
        let place = Place {
            string: 6,
            fret: 3,
            ..Place::default()
        };
        let slices = [0, 24, 48].map(|at| Slice {
            at,
            duration: 24,
            notes: vec![ring(0, 80)],
        });
        let two = [Slice {
            at: 0,
            duration: 24,
            notes: vec![
                ring(-24, 6),
                Span {
                    id: 1,
                    ..ring(0, 24)
                },
            ],
        }];
        let next = [Slice {
            at: 0,
            duration: 8,
            notes: vec![ring(-72, 8)],
        }];
        let read = |slices: &[Slice], alone| -> Vec<String> {
            let e = tab_bar(
                slices,
                &[Some(place), Some(Place { fret: 0, ..place })],
                6,
                alone,
                DIV,
            );
            let frets = e.marks.into_iter().filter_map(|m| match m.ink {
                Ink::Fret { text, .. } => Some(text),
                _ => None,
            });
            frets.collect()
        };
        // No stem stands without a number.
        assert_eq!(read(&slices, true), ["3", "(3)", "(3)"]);
        assert_eq!(read(&slices, false), ["3"], "the notes above show the ties");
        assert_eq!(read(&next, false), ["(3)"]);
        assert_eq!(read(&two, true), ["0"], "a new note takes over its string");
    }

    #[test]
    fn a_page_is_laid_out_once_until_it_changes() {
        let mut p = song();
        let mut o = Score::new(&p);
        let a = laid(&p, &mut o);
        assert!(Arc::ptr_eq(&a, &laid(&p, &mut o.clone())));
        p.tracks[2].clips[0].notes[0].pitch += 2;
        let b = laid(&p, &mut o);
        assert!(!Arc::ptr_eq(&a, &b));
        // Only the edited part is engraved again.
        let same = a.rows.iter().zip(&b.rows).map(|(a, b)| Arc::ptr_eq(a, b));
        assert_eq!(same.filter(|s| !s).count(), 1);
    }
}
