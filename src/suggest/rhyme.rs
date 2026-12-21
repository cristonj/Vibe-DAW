//! Approximate English rhymes and syllables from spelling.

/// Words whose spelling points at the wrong sound.
const ODD: &[(&str, &str)] = &[
    ("again", "EYN"),
    ("said", "ED"),
    ("dead", "ED"),
    ("head", "ED"),
    ("instead", "ED"),
    ("ahead", "ED"),
    ("bread", "ED"),
    ("thread", "ED"),
    ("overhead", "ED"),
    ("read", "ED"),
    ("great", "EYT"),
    ("break", "EYK"),
    ("steak", "EYK"),
    ("they", "EY"),
    ("grey", "EY"),
    ("key", "EE"),
    ("money", "EE"),
    ("honey", "EE"),
    ("me", "EE"),
    ("be", "EE"),
    ("we", "EE"),
    ("he", "EE"),
    ("she", "EE"),
    ("sea", "EE"),
    ("the", "UH"),
    ("you", "OO"),
    ("do", "OO"),
    ("to", "OO"),
    ("two", "OO"),
    ("who", "OO"),
    ("shoe", "OO"),
    ("through", "OO"),
    ("into", "OO"),
    ("blue", "OO"),
    ("move", "OOV"),
    ("prove", "OOV"),
    ("love", "UV"),
    ("above", "UV"),
    ("of", "UV"),
    ("come", "UM"),
    ("some", "UM"),
    ("home", "OHM"),
    ("one", "UN"),
    ("done", "UN"),
    ("gone", "ON"),
    ("on", "ON"),
    ("dawn", "ON"),
    ("drawn", "ON"),
    ("now", "AU"),
    ("how", "AU"),
    ("cow", "AU"),
    ("allow", "AU"),
    ("somehow", "AU"),
    ("own", "OHN"),
    ("known", "OHN"),
    ("grown", "OHN"),
    ("thrown", "OHN"),
    ("shown", "OHN"),
    ("blown", "OHN"),
    ("four", "OR"),
    ("your", "OR"),
    ("pour", "OR"),
    ("war", "OR"),
    ("hour", "AUR"),
    ("our", "AUR"),
    ("wear", "AIR"),
    ("bear", "AIR"),
    ("there", "AIR"),
    ("where", "AIR"),
    ("their", "AIR"),
    ("everywhere", "AIR"),
    ("nowhere", "AIR"),
    ("prayer", "AIR"),
    ("here", "EER"),
    ("eye", "AI"),
    ("eyes", "AI"),
    ("goodbye", "AI"),
    ("buy", "AI"),
    ("weight", "EYT"),
    ("eight", "EYT"),
    ("give", "IV"),
    ("live", "IV"),
    ("though", "OH"),
    ("go", "OH"),
    ("no", "OH"),
    ("so", "OH"),
    ("ago", "OH"),
    ("hold", "OHLD"),
    ("half", "AF"),
    ("laugh", "AF"),
    ("walk", "OK"),
    ("talk", "OK"),
    ("was", "UZ"),
    ("does", "UZ"),
    ("what", "UT"),
    ("i", "AI"),
];

/// Endings that share a sound. Longer spellings come before shorter ones.
const ENDINGS: &[(&str, &str)] = &[
    ("eight", "EYT"),
    ("ought", "OT"),
    ("aught", "OT"),
    ("ound", "AUND"),
    ("owned", "OHN"),
    ("ight", "AIT"),
    ("eign", "EYN"),
    ("eigh", "EY"),
    ("ance", "ANS"),
    ("ench", "ENCH"),
    ("ite", "AIT"),
    ("yte", "AIT"),
    ("ind", "AIN"),
    ("ine", "AIN"),
    ("ign", "AIN"),
    ("oor", "OR"),
    ("ore", "OR"),
    ("oar", "OR"),
    ("ain", "EYN"),
    ("ane", "EYN"),
    ("ein", "EYN"),
    ("eet", "EET"),
    ("eat", "EET"),
    ("ete", "EET"),
    ("eep", "EEP"),
    ("eap", "EEP"),
    ("eel", "EEL"),
    ("eal", "EEL"),
    ("eam", "EEM"),
    ("eem", "EEM"),
    ("een", "EEN"),
    ("ean", "EEN"),
    ("ear", "EER"),
    ("eer", "EER"),
    ("air", "AIR"),
    ("are", "AIR"),
    ("ere", "EER"),
    ("ame", "EYM"),
    ("aim", "EYM"),
    ("ace", "EYS"),
    ("ase", "EYS"),
    ("ake", "EYK"),
    ("ate", "EYT"),
    ("ait", "EYT"),
    ("ave", "EYV"),
    ("ade", "EYD"),
    ("ail", "EYL"),
    ("ale", "EYL"),
    ("age", "EYJ"),
    ("ile", "AIL"),
    ("ime", "AIM"),
    ("yme", "AIM"),
    ("ide", "AID"),
    ("ied", "AID"),
    ("ire", "AIR2"),
    ("ice", "AIS"),
    ("ise", "AIZ"),
    ("ife", "AIF"),
    ("ive", "AIV"),
    ("ike", "AIK"),
    ("old", "OHLD"),
    ("one", "OHN"),
    ("ome", "OHM"),
    ("oam", "OHM"),
    ("oad", "OHD"),
    ("ode", "OHD"),
    ("ope", "OHP"),
    ("ose", "OHZ"),
    ("oke", "OHK"),
    ("ove", "OHV"),
    ("oat", "OHT"),
    ("ote", "OHT"),
    ("oon", "OON"),
    ("une", "OON"),
    ("oom", "OOM"),
    ("ool", "OOL"),
    ("ule", "OOL"),
    ("oot", "OOT"),
    ("uit", "OOT"),
    ("ute", "OOT"),
    ("own", "AUN"),
    ("out", "AUT"),
    ("all", "OL"),
    ("awl", "OL"),
    ("ong", "ONG"),
    ("ing", "ING"),
    ("ang", "ANG"),
    ("ung", "UNG"),
    ("igh", "AI"),
    ("uy", "AI"),
    ("ie", "AI"),
    ("ay", "EY"),
    ("ey", "EE"),
    ("ee", "EE"),
    ("ea", "EE"),
    ("ow", "OH"),
    ("oe", "OH"),
    ("oo", "OO"),
    ("ue", "OO"),
    ("ew", "OO"),
    ("or", "OR"),
    ("un", "UN"),
    ("ed", "ED"),
];

fn clean(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(super) fn last_word(line: &str) -> String {
    line.split_whitespace()
        .rev()
        .map(clean)
        .find(|w| !w.is_empty())
        .unwrap_or_default()
}

/// A sound class for the end of a line. Lines with equal classes rhyme.
pub(super) fn sound(line: &str) -> Option<String> {
    let word = last_word(line);
    let find = |w: &str| ODD.iter().find(|(k, _)| *k == w).map(|(_, v)| *v);
    if let Some(s) = find(&word) {
        return Some(s.into());
    }
    // A plural still rhymes with a singular when sung.
    let stem = word
        .strip_suffix('s')
        .filter(|w| w.len() > 2 && !w.ends_with('s'))
        .unwrap_or(&word);
    if let Some(s) = find(stem) {
        return Some(s.into());
    }
    if stem.ends_with('y')
        && !stem.ends_with("ay")
        && !stem.ends_with("ey")
        && !stem.ends_with("uy")
    {
        return Some(if syllables(stem) == 1 { "AI" } else { "EE" }.into());
    }
    // A silent past tense is not a rhyme with bed.
    let past = stem.ends_with("ed") && stem.chars().count() > 4;
    if !past && let Some((_, s)) = ENDINGS.iter().find(|(k, _)| stem.ends_with(k)) {
        return Some((*s).into());
    }
    let stem = if past {
        stem.trim_end_matches("ed")
    } else {
        stem
    };
    let chars: Vec<char> = stem.chars().collect();
    let vowel = |c: char| "aeiouyàáâäãåèéêëìíîïòóôöõùúûü".contains(c);
    let end = chars.len() - usize::from(chars.len() > 2 && chars.ends_with(&['e']));
    let last = chars[..end].iter().rposition(|&c| vowel(c))?;
    let first = chars[..last]
        .iter()
        .rposition(|&c| !vowel(c))
        .map_or(0, |i| i + 1);
    let tail: String = chars[first..].iter().collect();
    (tail.chars().count() > 1).then_some(tail)
}

pub(super) fn syllables(text: &str) -> usize {
    text.split_whitespace()
        .map(clean)
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut count: usize = 0;
            let mut previous = false;
            for c in w.chars() {
                let vowel = "aeiouyàáâäãåèéêëìíîïòóôöõùúûü".contains(c);
                count += usize::from(vowel && !previous);
                previous = vowel;
            }
            let silent = w.ends_with('e') && !w.ends_with("le") && !w.ends_with("ee")
                || w.ends_with("ed") && !w.ends_with("ted") && !w.ends_with("ded");
            count
                .saturating_sub(usize::from(silent && count > 1))
                .max(1)
        })
        .sum()
}

#[test]
fn rhymes_by_sound_and_counts_sung_syllables() {
    for (a, b) in [
        ("tonight", "white"),
        ("the second floor", "wore"),
        ("said", "bed"),
        ("through", "blue"),
        ("the rain", "again"),
        ("windows", "slow"),
        ("sky", "goodbye"),
        ("street", "heartbeat"),
    ] {
        assert_eq!(sound(a), sound(b), "{a} / {b}");
    }
    assert_ne!(sound("walked"), sound("bed"));
    assert_ne!(sound("home"), sound("some"));
    assert_eq!(syllables("Leave the last light on"), 5);
    assert_eq!(syllables("We don’t sleep anymore"), 6);
    assert_eq!(sound("…"), None);
}
