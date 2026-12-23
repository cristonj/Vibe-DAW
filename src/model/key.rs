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
