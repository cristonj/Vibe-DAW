//! Clefs, instruments and the spelling of pitches.
use super::{hands::*, *};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Clef {
    /// Two staves, one for each hand.
    Grand,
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
pub(super) const CLEFS: [Clef; 10] = [
    Grand, Treble, Bass, Alto, Tenor, Soprano, Mezzo, Baritone, French, Percussion,
];
impl Clef {
    // Display name, MusicXML sign, line from bottom, diatonic index at bottom (C0 = 0).
    pub(super) fn info(self) -> (&'static str, &'static str, i32, i32) {
        match self {
            Grand => ("Grand staff", "G", 2, 30),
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
    ("Piano", Grand, 0),
    ("Piano right", Treble, 0),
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

/// What a fretted part shows.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum View {
    Both,
    Tab,
    Notes,
}
impl View {
    pub const ALL: [Self; 3] = [Self::Both, Self::Tab, Self::Notes];
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "Notes and tab",
            Self::Tab => "Tab only",
            Self::Notes => "Notes only",
        }
    }
}

#[derive(Clone)]
pub(super) struct Part {
    pub id: u64,
    pub on: bool,
    pub instrument: String,
    pub clef: Clef,
    pub shift: i32,
    pub view: View,
    /// None picks the simplest tuning that reaches every note.
    pub tuning: Option<usize>,
    /// Let the first notes heard in a recording pick the clef.
    pub auto: bool,
    pub listening: bool,
    pub heard: Option<std::sync::Arc<listen::Reading>>,
}
impl Part {
    pub fn set_instrument(&mut self, name: &str, clef: Clef, shift: i32) {
        self.instrument = name.into();
        self.clef = clef;
        self.shift = shift;
        self.tuning = None;
        self.auto = false;
    }
    pub fn new(t: &Track) -> Self {
        let inst = match t.sound {
            Sound::Drums => "Drum kit",
            Sound::Bass => "Bass guitar",
            Sound::Keys => "Piano",
            Sound::Pluck => "Guitar",
            Sound::Audio => named(&t.name),
            _ => "Custom",
        };
        let &(_, mut clef, shift) = PARTS.iter().find(|p| p.0 == inst).unwrap();
        if matches!(inst, "Piano" | "Custom") && has_notes(t) {
            clef = fitting(t, inst == "Piano");
        }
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
            view: View::Both,
            tuning: None,
            auto: t.sound == Sound::Audio
                && !has_notes(t)
                && !matches!(inst, "Bass guitar" | "Drum kit"),
            listening: false,
            heard: None,
        }
    }
    pub fn shift(&self, concert: bool) -> i32 {
        // Guitars and basses are written an octave up even in concert pitch.
        if self.clef == Percussion || concert && self.shift % 12 != 0 {
            0
        } else {
            self.shift
        }
    }
    /// Whole octaves between the page and the sound, marked at the clef.
    pub fn octaves(&self) -> i32 {
        if self.clef == Percussion || self.shift % 12 != 0 {
            0
        } else {
            self.shift / 12
        }
    }
    /// The tuning in use on a fretted instrument.
    pub fn tuned(&self, lowest: u8) -> Option<&'static Tuning> {
        let all = tunings(&self.instrument);
        if all.is_empty() {
            return None;
        }
        Some(
            self.tuning
                .and_then(|i| all.get(i))
                .unwrap_or_else(|| reaching(all, lowest)),
        )
    }
}
/// The clef that keeps most notes near the staff.
pub(super) fn fitting(t: &Track, hands: bool) -> Clef {
    let mut pitches: Vec<u8> = t
        .clips
        .iter()
        .flat_map(|c| c.notes.iter().map(|n| n.pitch))
        .collect();
    pitches.sort_unstable();
    let at = |part: usize| pitches[(pitches.len() - 1) * part / 20];
    if hands && at(1) < 55 && at(19) > 64 {
        Grand
    } else if at(10) < 56 {
        Bass
    } else {
        Treble
    }
}

/// The likely instrument of a recording from its track name.
fn named(name: &str) -> &'static str {
    let name = name.to_lowercase();
    [
        ("drum", "Drum kit"),
        ("kick", "Drum kit"),
        ("snare", "Drum kit"),
        ("hihat", "Drum kit"),
        ("hi-hat", "Drum kit"),
        ("hi hat", "Drum kit"),
        ("cymbal", "Drum kit"),
        ("percussion", "Drum kit"),
        ("voc", "Voice"),
        ("vox", "Voice"),
        ("voice", "Voice"),
        ("sing", "Voice"),
        ("choir", "Voice"),
        ("bass", "Bass guitar"),
        ("guitar", "Guitar"),
        ("gtr", "Guitar"),
        ("piano", "Piano"),
        ("violin", "Violin"),
        ("cello", "Cello"),
        ("flute", "Flute"),
    ]
    .iter()
    .find(|(word, _)| name.contains(word))
    .map_or("Custom", |n| n.1)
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
}
impl Pitch {
    pub fn new(n: u8, part: &Part, concert: bool, f: i32) -> Self {
        if part.clef == Percussion {
            let pos = match n {
                35 | 36 => 1,
                37..=40 => 5,
                42 | 46 => 9,
                44 => -1,
                49 => 10,
                52 | 55 | 57 => 11,
                51 | 53 | 59 => 8,
                41 | 43 => 3,
                48 | 50 => 7,
                _ => 6,
            };
            return Self {
                index: 30 + pos,
                alter: 0,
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
        }
    }
    pub fn step(self) -> char {
        b"CDEFGAB"[self.index.rem_euclid(7) as usize] as char
    }
    /// `octaves` is how far above the sound the note is written.
    pub fn label(self, octaves: i32) -> String {
        format!(
            "{}{}{}",
            self.step(),
            match self.alter {
                -1 => "b",
                1 => "#",
                _ => "",
            },
            self.index.div_euclid(7) - octaves
        )
    }
}

/// Cymbals are written with crosses, drums with round heads.
pub(super) fn cymbal(midi: u8) -> bool {
    matches!(midi, 42 | 44 | 46 | 49 | 51..=53 | 55 | 57 | 59)
}
pub(super) const OPEN_HAT: u8 = 46;
pub(super) fn drum_name(midi: u8) -> &'static str {
    match midi {
        41 | 43 => "Low tom",
        47 => "Mid tom",
        48 | 50 => "High tom",
        44 => "Foot hat",
        51 | 53 | 59 => "Ride",
        52 | 55 | 57 => "Crash",
        _ => crate::model::DRUMS
            .iter()
            .find(|d| d.0 == midi)
            .map_or("", |d| d.1),
    }
}
