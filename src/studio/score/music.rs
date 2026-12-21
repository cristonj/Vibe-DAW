//! A read-only, quantized projection of the clips. Every duration, including
//! silence, is shared by the page and MusicXML. The project stays untouched.
use super::*;

pub(super) const DIV: i32 = 8; // ticks per quarter
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Clef {
    Treble,
    Bass,
    Alto,
    Tenor,
    Soprano,
    Mezzo,
    Baritone,
    French,
    Percussion,
}
use Clef::*;
pub(super) const CLEFS: [Clef; 9] = [
    Treble, Bass, Alto, Tenor, Soprano, Mezzo, Baritone, French, Percussion,
];
impl Clef {
    // Display name, MusicXML sign, line from bottom, diatonic index at bottom (C0 = 0).
    pub(super) fn info(self) -> (&'static str, &'static str, i32, i32) {
        match self {
            Treble => ("Treble", "G", 2, 30),
            Bass => ("Bass", "F", 4, 18),
            Alto => ("Alto", "C", 3, 24),
            Tenor => ("Tenor", "C", 4, 22),
            Soprano => ("Soprano", "C", 1, 28),
            Mezzo => ("Mezzo-soprano", "C", 2, 26),
            Baritone => ("Baritone", "C", 5, 20),
            French => ("French violin", "G", 1, 32),
            Percussion => ("Percussion", "percussion", 3, 30),
        }
    }
}
pub(super) const PARTS: &[(&str, Clef, i32)] = &[
    ("Piano", Treble, 0),
    ("Piano left", Bass, 0),
    ("Voice", Treble, 0),
    ("Guitar", Treble, 12),
    ("Bass guitar", Bass, 12),
    ("Double bass", Bass, 12),
    ("Violin", Treble, 0),
    ("Viola", Alto, 0),
    ("Cello", Bass, 0),
    ("Flute", Treble, 0),
    ("Piccolo", Treble, -12),
    ("Oboe", Treble, 0),
    ("Clarinet in Bb", Treble, 2),
    ("Bassoon", Bass, 0),
    ("Alto sax", Treble, 9),
    ("Tenor sax", Treble, 14),
    ("Trumpet in Bb", Treble, 2),
    ("Horn in F", Treble, 7),
    ("Trombone", Bass, 0),
    ("Tuba", Bass, 0),
    ("Drum kit", Percussion, 0),
    ("Custom", Treble, 0),
];

#[derive(Clone)]
pub(super) struct Part {
    pub id: u64,
    pub on: bool,
    pub instrument: String,
    pub clef: Clef,
    pub shift: i32,
}
impl Part {
    pub fn new(t: &Track) -> Self {
        let inst = match t.sound {
            Sound::Drums => "Drum kit",
            Sound::Bass => "Bass guitar",
            Sound::Keys => "Piano",
            Sound::Pluck => "Guitar",
            _ => "Custom",
        };
        let &(_, clef, shift) = PARTS.iter().find(|p| p.0 == inst).unwrap();
        Self {
            id: t.id.0,
            on: true,
            instrument: if inst == "Custom" {
                t.sound.name().into()
            } else {
                inst.into()
            },
            clef,
            shift,
        }
    }
    pub fn shift(&self, concert: bool) -> i32 {
        if concert || self.clef == Percussion {
            0
        } else {
            self.shift
        }
    }
}

/// Spell by fifths, including the boundary pitches B sharp and C flat.
pub(super) fn fifths(key: &str, shift: i32) -> i32 {
    let k = key.to_ascii_lowercase().replace('♭', "b").replace('♯', "#");
    let mut chars = k.trim().chars();
    let Some(i) = chars.next().and_then(|c| "fcgdaeb".find(c)) else {
        return 0;
    };
    let rest = chars.as_str();
    let sign = if rest.starts_with('#') {
        1
    } else if rest.starts_with('b') {
        -1
    } else {
        0
    };
    let mode = rest.trim_start_matches(['#', 'b']).trim();
    let minor = mode == "m" || mode.starts_with("min");
    let mut f = i as i32 - 1 + sign * 7 - if minor { 3 } else { 0 } + shift.rem_euclid(12) * 7;
    if !(-7..=7).contains(&f) {
        f = (f + 5).rem_euclid(12) - 5;
    }
    f
}
pub(super) fn key_alter(index: i32, f: i32) -> i32 {
    let order = [3, 0, 4, 1, 5, 2, 6];
    let n = order
        .iter()
        .position(|x| *x == index.rem_euclid(7))
        .unwrap() as i32;
    if n < f {
        1
    } else if 6 - n < -f {
        -1
    } else {
        0
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Pitch {
    pub index: i32,
    pub alter: i32,
    pub midi: u8,
}
impl Pitch {
    pub fn new(n: u8, part: &Part, concert: bool, f: i32) -> Self {
        if part.clef == Percussion {
            let pos = match n {
                35 | 36 => 1,
                37..=40 => 5,
                42 | 46 => 9,
                49 | 57 => 11,
                51 => 8,
                41 | 43 => 2,
                45 | 47 => 4,
                48 | 50 => 7,
                _ => 6,
            };
            return Self {
                index: 30 + pos,
                alter: 0,
                midi: n,
            };
        }
        let note = i32::from(n) + part.shift(concert) - 12;
        let mut best = (100, 0, 0);
        for (i, pc) in [0, 2, 4, 5, 7, 9, 11].into_iter().enumerate() {
            let a = (note - pc + 6).rem_euclid(12) - 6;
            if a.abs() > 1 {
                continue;
            }
            let index = (note - pc - a) / 12 * 7 + i as i32;
            let cost = (a - key_alter(index, f)).abs() * 4
                + a.abs() * 2
                + i32::from(if f < 0 { a > 0 } else { a < 0 });
            best = best.min((cost, index, a));
        }
        Self {
            index: best.1,
            alter: best.2,
            midi: n,
        }
    }
    pub fn step(self) -> char {
        b"CDEFGAB"[self.index.rem_euclid(7) as usize] as char
    }
    pub fn label(self) -> String {
        format!(
            "{}{}{}",
            self.step(),
            match self.alter {
                -1 => "b",
                1 => "#",
                _ => "",
            },
            self.index.div_euclid(7)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub start: i32,
    pub end: i32,
    pub midi: u8,
}
pub(super) struct Slice {
    pub at: i32,
    pub duration: i32,
    pub notes: Vec<Span>,
}
pub(super) fn measure(p: &Project, t: &Track, bar: u32, options: &Score) -> Vec<Slice> {
    let from = p.meter.bar_start(bar);
    let to = p.meter.bar_end(bar);
    let len = ((to - from) * DIV as f32).round() as i32;
    let grid = options.grid as f32;
    let tick = |b: f32| (((b - from) * DIV as f32 / grid).round() * grid) as i32;
    let mut notes = vec![];
    let mut boundaries = vec![0, len];
    for c in &t.clips {
        if c.start >= to || c.end() <= from || c.muted && !options.muted {
            continue;
        }
        for n in &c.notes {
            let a = c.start + n.start;
            let b = (a + n.duration).min(c.end());
            if a >= to || b <= from || b <= a {
                continue;
            }
            let start = tick(a);
            let end = tick(b).max(start + options.grid);
            if end <= 0 || start >= len {
                continue;
            }
            boundaries.extend([start.max(0), end.min(len)]);
            notes.push(Span {
                start,
                end,
                midi: n.pitch,
            });
        }
    }
    notes.sort_by_key(|s| (s.start, s.midi));
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut slices = vec![];
    let mut active = std::collections::BTreeMap::<u8, Span>::new();
    let mut it = notes.into_iter().peekable();
    for pair in boundaries.windows(2) {
        let mut at = pair[0];
        active.retain(|_, n| n.end > at);
        while let Some(n) = it.next_if(|n| n.start <= at) {
            active
                .entry(n.midi)
                .and_modify(|old| {
                    old.start = n.start;
                    old.end = old.end.max(n.end)
                })
                .or_insert(n);
        }
        while at < pair[1] {
            let remaining = pair[1] - at;
            let duration = if active.is_empty() && at == 0 && remaining == len {
                len
            } else {
                *[32, 24, 16, 12, 8, 6, 4, 3, 2, 1]
                    .iter()
                    .find(|d| **d <= remaining)
                    .unwrap()
            };
            slices.push(Slice {
                at,
                duration,
                notes: active.values().copied().collect(),
            });
            at += duration;
        }
    }
    slices
}
pub(super) fn value(ticks: i32) -> (&'static str, bool) {
    (
        match ticks {
            32.. => "whole",
            16.. => "half",
            8.. => "quarter",
            4.. => "eighth",
            2.. => "16th",
            _ => "32nd",
        },
        matches!(ticks, 3 | 6 | 12 | 24),
    )
}

// Standard tuning, highest string first. Prefer low positions and reserve
// each string once within a chord. Unplayable notes receive no suggestion.
pub(super) fn fingers(part: &Part, notes: &[Span]) -> Vec<String> {
    let open: &[i32] = match part.instrument.as_str() {
        "Guitar" => &[64, 59, 55, 50, 45, 40],
        "Bass guitar" | "Double bass" => &[43, 38, 33, 28],
        "Violin" => &[76, 69, 62, 55],
        "Viola" => &[69, 62, 55, 48],
        "Cello" => &[57, 50, 43, 36],
        _ => &[],
    };
    let mut result = vec![String::new(); notes.len()];
    let mut string = 0;
    for (i, n) in notes.iter().enumerate().rev() {
        let m = i32::from(n.midi);
        if !open.is_empty() {
            if let Some((s, fret)) = open
                .iter()
                .enumerate()
                .skip(string)
                .map(|(s, b)| (s, m - b))
                .find(|(_, f)| (0..=24).contains(f))
            {
                result[i] = format!("{}:{}", s + 1, fret);
                string = s + 1;
            }
        } else if part.instrument == "Trumpet in Bb" && (52..=82).contains(&m) {
            let lower = [58, 65, 70, 74, 77, 80, 82]
                .into_iter()
                .find(|b| *b >= m)
                .unwrap()
                - m;
            result[i] = ["0", "2", "1", "12", "23", "13", "123"][lower as usize].into();
        } else if part.instrument.starts_with("Piano")
            && (2..=5).contains(&notes.len())
            && notes.last().unwrap().midi - notes[0].midi <= 12
        {
            let rank = if part.instrument == "Piano left" {
                notes.len() - 1 - i
            } else {
                i
            };
            result[i] = (1 + (rank * 4 + (notes.len() - 1) / 2) / (notes.len() - 1)).to_string();
        }
    }
    result
}
