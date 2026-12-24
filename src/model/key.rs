//! Read key names and spell notes the way a key writes them.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyMode {
    Major,
    Minor,
    HarmonicMinor,
    MelodicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
}
use KeyMode::*;

impl KeyMode {
    pub const ALL: [Self; 12] = [
        Major,
        Minor,
        HarmonicMinor,
        MelodicMinor,
        Dorian,
        Phrygian,
        Lydian,
        Mixolydian,
        Locrian,
        MajorPentatonic,
        MinorPentatonic,
        Blues,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Major => "major",
            Minor => "minor",
            HarmonicMinor => "harmonic minor",
            MelodicMinor => "melodic minor",
            Dorian => "dorian",
            Phrygian => "phrygian",
            Lydian => "lydian",
            Mixolydian => "mixolydian",
            Locrian => "locrian",
            MajorPentatonic => "major pentatonic",
            MinorPentatonic => "minor pentatonic",
            Blues => "blues",
        }
    }
    pub fn title(self) -> String {
        let name = self.name();
        name[..1].to_uppercase() + &name[1..]
    }
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "" | "maj" | "ionian" => Major,
            "m" | "min" | "natural minor" | "aeolian" => Minor,
            "harm minor" | "harm min" | "harmonic min" => HarmonicMinor,
            "mel minor" | "mel min" | "melodic min" => MelodicMinor,
            "mixo" => Mixolydian,
            "pentatonic" | "pentatonic major" | "maj pentatonic" => MajorPentatonic,
            "pentatonic minor" | "min pentatonic" => MinorPentatonic,
            _ => return Self::ALL.into_iter().find(|m| m.name() == text),
        })
    }
    /// The notes of the scale above its root.
    fn steps(self) -> &'static [u8] {
        match self {
            MajorPentatonic => &[0, 2, 4, 7, 9],
            MinorPentatonic => &[0, 3, 5, 7, 10],
            Blues => &[0, 3, 5, 6, 7, 10],
            _ => match &SEVEN[self.parent()] {
                (_, steps, _) => steps,
            },
        }
    }
    fn parent(self) -> usize {
        let mode = match self {
            MajorPentatonic => Major,
            MinorPentatonic | Blues => Minor,
            mode => mode,
        };
        SEVEN.iter().position(|s| s.0 == mode).unwrap_or(0)
    }
}

/// Every seven-note scale, and how far its signature is from the major one.
const SEVEN: [(KeyMode, [u8; 7], i32); 9] = [
    (Major, [0, 2, 4, 5, 7, 9, 11], 0),
    (Minor, [0, 2, 3, 5, 7, 8, 10], -3),
    (HarmonicMinor, [0, 2, 3, 5, 7, 8, 11], -3),
    (MelodicMinor, [0, 2, 3, 5, 7, 9, 11], -3),
    (Dorian, [0, 2, 3, 5, 7, 9, 10], -2),
    (Phrygian, [0, 1, 3, 5, 7, 8, 10], -4),
    (Lydian, [0, 2, 4, 6, 7, 9, 11], 1),
    (Mixolydian, [0, 2, 4, 5, 7, 9, 10], -1),
    (Locrian, [0, 1, 3, 5, 6, 8, 10], -5),
];

/// A key such as "F minor", "Bb", "f♯m" or "D dorian".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SongKey {
    /// The root's place in the line of fifths. F is -1, C is 0, F# is 6.
    line: i32,
    pub mode: KeyMode,
}

impl SongKey {
    pub fn parse(text: &str) -> Option<Self> {
        let text = plain(text).replace(['_', '-'], " ");
        let text = text
            .trim_end_matches('.')
            .replace(" sharp", "#")
            .replace(" flat", "b");
        let mut chars = text.chars();
        let line = chars.next().and_then(|c| "fcgdaeb".find(c))? as i32 - 1;
        let rest = chars.as_str();
        let (bend, mode) = match rest.as_bytes().first() {
            Some(b'#') => (7, &rest[1..]),
            Some(b'b') => (-7, &rest[1..]),
            _ => (0, rest),
        };
        let mode = mode.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(Self {
            line: line + bend,
            mode: KeyMode::parse(&mode)?,
        })
    }
    /// The usual spelling of a root in a mode, with the fewest accidentals.
    pub fn new(root: u8, mode: KeyMode) -> Self {
        let line = i32::from(root) * 7;
        let shift = SEVEN[mode.parent()].2;
        // F# major has six sharps, but Eb minor is more usual than D# minor.
        let flats = if SEVEN[mode.parent()].1[2] == 3 { 6 } else { 5 };
        let signature = (line + shift + flats).rem_euclid(12) - flats;
        Self {
            line: signature - shift,
            mode,
        }
    }
    pub fn root(self) -> u8 {
        (self.line * 7).rem_euclid(12) as u8
    }
    pub fn mask(self) -> [bool; 12] {
        let mut mask = [false; 12];
        for step in self.mode.steps() {
            mask[usize::from(self.root() + step) % 12] = true;
        }
        mask
    }
    /// The seven-note scale chords come from, also for five-note scales.
    pub fn seven(self) -> [u8; 7] {
        SEVEN[self.mode.parent()].1
    }
    /// Whether its home chord is minor.
    pub fn minor(self) -> bool {
        self.seven()[2] == 3
    }
    /// Sharps in the signature, or flats when negative. It can pass seven.
    pub fn fifths(self) -> i32 {
        self.line + SEVEN[self.mode.parent()].2
    }
    pub fn flats(self) -> bool {
        self.fifths() < 0
    }
    pub fn root_name(self) -> String {
        let at = self.line + 1;
        let letter = ["F", "C", "G", "D", "A", "E", "B"][at.rem_euclid(7) as usize];
        let bend = match at.div_euclid(7) {
            0 => "",
            1 => "#",
            _ => "b",
        };
        format!("{letter}{bend}")
    }
    pub fn name(self) -> String {
        format!("{} {}", self.root_name(), self.mode.name())
    }
}
fn plain(key: &str) -> String {
    key.trim()
        .to_lowercase()
        .replace('♭', "b")
        .replace('♯', "#")
}

/// Whether a key is written with flats. An unknown key keeps sharps.
pub(crate) fn flats(key: &str) -> bool {
    SongKey::parse(key).is_some_and(SongKey::flats)
}

const SHARPS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const FLATS: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];
pub(crate) fn note_name(pitch: u8, flats: bool) -> &'static str {
    let names = if flats { FLATS } else { SHARPS };
    names[pitch as usize % 12]
}
/// The stable name used in saved names and by the Producer. Always sharps.
pub fn pitch_name(n: u8) -> String {
    spell(n, false)
}
/// The name to show for a note in a key.
pub fn pitch_name_in(n: u8, key: &str) -> String {
    spell(n, flats(key))
}
/// Reads a note such as "F#3", "gb3" or its MIDI number.
pub fn parse_pitch(text: &str) -> Option<u8> {
    let text = plain(text);
    if let Ok(n) = text.parse::<u8>() {
        return (n < 128).then_some(n);
    }
    let at = text.find(|c: char| c == '-' || c.is_ascii_digit())?;
    let (name, octave) = text.split_at(at);
    let mut letters = name.chars();
    let step = match letters.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let bend = match letters.as_str() {
        "" => 0,
        "#" => 1,
        "b" => -1,
        _ => return None,
    };
    let octave: i32 = octave.parse().ok()?;
    u8::try_from((octave.clamp(-9, 99) + 1) * 12 + step + bend)
        .ok()
        .filter(|n| *n < 128)
}
fn spell(n: u8, flats: bool) -> String {
    format!("{}{}", note_name(n, flats), n as i16 / 12 - 1)
}

#[test]
fn notes_are_spelled_by_their_key() {
    assert_eq!(pitch_name_in(63, "F minor"), "Eb4");
    assert_eq!(pitch_name_in(61, "Ab"), "Db4");
    assert_eq!(pitch_name_in(66, "Gb major"), "Gb4");
    assert_eq!(pitch_name_in(63, "E♭ minor"), "Eb4");
    assert_eq!(pitch_name_in(68, "E major"), "G#4");
    assert_eq!(pitch_name_in(61, "C# major"), "C#4");
    assert_eq!(pitch_name_in(61, "B minor"), "C#4");
    assert_eq!(pitch_name_in(61, "Hijaz"), "C#4");
    assert_eq!(pitch_name(63), "D#4");
}

#[test]
fn notes_can_be_typed_by_name_or_number() {
    for (text, pitch) in [
        ("F#3", 54),
        ("gb3", 54),
        (" 54 ", 54),
        ("C-1", 0),
        ("b♭4", 70),
        ("B4", 71),
        ("G9", 127),
    ] {
        assert_eq!(parse_pitch(text), Some(pitch), "{text}");
    }
    for text in ["", "H2", "G#9", "128", "F##3", "C", "-1"] {
        assert_eq!(parse_pitch(text), None, "{text}");
    }
    assert!((0..128).all(|n| parse_pitch(&pitch_name(n)) == Some(n)));
}

#[test]
fn keys_are_read_the_way_people_write_them() {
    for (text, name) in [
        ("F minor", "F minor"),
        ("F min.", "F minor"),
        ("Fm", "F minor"),
        ("f♯m", "F# minor"),
        ("Bb", "Bb major"),
        ("B", "B major"),
        ("bbm", "Bb minor"),
        ("E flat major", "Eb major"),
        ("D dorian", "D dorian"),
        ("a harmonic_minor", "A harmonic minor"),
        ("G pentatonic minor", "G minor pentatonic"),
        ("C#  Mixolydian", "C# mixolydian"),
        ("E blues", "E blues"),
    ] {
        assert_eq!(SongKey::parse(text).unwrap().name(), name, "{text}");
    }
    for text in [
        "",
        "H minor",
        "Fm7",
        "Cmaj7",
        "G major7",
        "Hijaz",
        "minor",
        "C dorian minor",
    ] {
        assert_eq!(SongKey::parse(text), None, "{text}");
    }
}

#[test]
fn keys_know_their_signature_and_notes() {
    for (text, fifths) in [
        ("C", 0),
        ("F minor", -4),
        ("Bb major", -2),
        ("F# major", 6),
        ("D dorian", 0),
        ("E phrygian", 0),
        ("F lydian", 0),
        ("G mixolydian", 0),
        ("B locrian", 0),
        ("A melodic minor", 0),
        ("A blues", 0),
        ("G# major", 8),
    ] {
        assert_eq!(SongKey::parse(text).unwrap().fifths(), fifths, "{text}");
    }
    let notes = |key: &str| {
        let mask = SongKey::parse(key).unwrap().mask();
        (0..12).filter(|&i| mask[i]).collect::<Vec<_>>()
    };
    assert_eq!(notes("D dorian"), notes("C major"));
    assert_eq!(notes("C blues"), [0, 3, 5, 6, 7, 10]);
    assert_eq!(notes("A harmonic minor"), [0, 2, 4, 5, 8, 9, 11]);
    for mode in KeyMode::ALL {
        for root in 0..12 {
            let key = SongKey::new(root, mode);
            assert_eq!(key.root(), root);
            assert_eq!(SongKey::parse(&key.name()), Some(key), "{}", key.name());
            assert!((-6..=6).contains(&key.fifths()), "{}", key.name());
        }
    }
}
