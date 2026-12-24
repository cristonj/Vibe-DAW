//! Read key names and spell notes the way a key writes them.

/// The root and mode of a major or minor key, such as "F minor", "Bb" or "f♯m".
pub(crate) fn parse_key(key: &str) -> Option<(u8, bool)> {
    let key = plain(key);
    let mut chars = key.chars();
    let mut root = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let mut mode = chars.as_str();
    if let Some(rest) = mode.strip_prefix('#') {
        root += 1;
        mode = rest;
    } else if let Some(rest) = mode.strip_prefix('b') {
        root += 11;
        mode = rest;
    }
    let minor = match mode.trim() {
        "" | "major" | "maj" => false,
        "minor" | "min" | "m" => true,
        _ => return None,
    };
    Some((root % 12, minor))
}
fn plain(key: &str) -> String {
    key.trim()
        .to_lowercase()
        .replace('♭', "b")
        .replace('♯', "#")
}

/// Whether a key is written with flats. An unknown key keeps sharps.
pub(crate) fn flats(key: &str) -> bool {
    let Some((root, minor)) = parse_key(key) else {
        return false;
    };
    match plain(key).as_bytes().get(1) {
        Some(b'b') => true,
        Some(b'#') => false,
        // Relative major on the flat side of the circle of fifths.
        _ => matches!(if minor { root + 3 } else { root } % 12, 1 | 3 | 5 | 8 | 10),
    }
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
