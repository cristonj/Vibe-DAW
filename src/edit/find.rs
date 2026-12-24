//! Find text and notes in a song, and replace what was found.
use super::*;
use std::ops::Range;

/// One place with matches, in song order within its kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub track: Option<usize>,
    pub clip: Option<usize>,
    pub text: String,
    pub beat: f32,
    pub count: usize,
}

/// Where `from` occurs in `text`, without overlaps. Ignoring case compares
/// letter by letter, so the ranges always fit the original spelling.
fn spans(text: &str, from: &str, case: bool) -> Vec<Range<usize>> {
    let same = |a: char, b: char| a == b || !case && a.to_lowercase().eq(b.to_lowercase());
    let mut found = vec![];
    let mut at = 0;
    while at < text.len() && !from.is_empty() {
        let mut rest = text[at..].chars();
        if from
            .chars()
            .all(|b| rest.next().is_some_and(|a| same(a, b)))
        {
            let end = text.len() - rest.as_str().len();
            found.push(at..end);
            at = end;
        } else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    found
}

/// Track names, clip names and lyrics holding this text.
pub fn find_text(p: &Project, from: &str, case: bool) -> Vec<Hit> {
    let mut hits = vec![];
    let mut add = |text: &str, track, clip, beat| {
        let count = spans(text, from, case).len();
        if count > 0 {
            hits.push(Hit {
                track,
                clip,
                text: text.into(),
                beat,
                count,
            });
        }
    };
    for (i, t) in p.tracks.iter().enumerate() {
        let first = t.clips.iter().map(|c| c.start).fold(f32::MAX, f32::min);
        let start = if t.clips.is_empty() { 0. } else { first };
        add(&t.name, Some(i), None, start);
        for (j, c) in t.clips.iter().enumerate() {
            add(&c.name, Some(i), Some(j), c.start);
        }
    }
    for c in &p.cues {
        add(&c.text, None, None, c.start);
    }
    hits
}
/// Clips with written notes at this pitch.
pub fn find_pitch(p: &Project, pitch: u8) -> Vec<Hit> {
    let clips = p.tracks.iter().enumerate();
    clips
        .flat_map(|(i, t)| t.clips.iter().enumerate().map(move |(j, c)| (i, j, c)))
        .filter_map(|(i, j, c)| {
            let count = c.notes.iter().filter(|n| n.pitch == pitch).count();
            (count > 0).then(|| Hit {
                track: Some(i),
                clip: Some(j),
                text: c.name.clone(),
                beat: c.start,
                count,
            })
        })
        .collect()
}

/// Replace text in track names, clip names and lyrics.
pub fn replace_text(p: &mut Project, from: &str, to: &str, case: bool) -> Result<String> {
    ensure!(!from.is_empty(), "Enter text to find");
    // Timed words repeat the text of their line, so they don't count.
    let count: usize = find_text(p, from, case).iter().map(|h| h.count).sum();
    let replace = |s: &mut String| {
        for r in spans(s, from, case).into_iter().rev() {
            s.replace_range(r, to);
        }
    };
    for t in &mut p.tracks {
        replace(&mut t.name);
        for c in &mut t.clips {
            replace(&mut c.name)
        }
    }
    for c in &mut p.cues {
        replace(&mut c.text);
        for w in &mut c.words {
            replace(&mut w.text)
        }
    }
    p.validate()?;
    Ok(format!("Replaced {count}"))
}
/// Replace one written MIDI pitch throughout the song.
pub fn replace_pitch(p: &mut Project, from: u8, to: u8) -> Result<String> {
    ensure!(from < 128 && to < 128, "Use MIDI pitches 0 to 127");
    let count: usize = find_pitch(p, from).iter().map(|h| h.count).sum();
    for t in &mut p.tracks {
        for c in &mut t.clips {
            for n in &mut c.notes {
                if n.pitch == from {
                    n.pitch = to
                }
            }
        }
    }
    p.validate()?;
    Ok(format!("Replaced {count}"))
}

#[test]
fn matches_ignore_case_and_keep_their_place() {
    assert_eq!(spans("Chorus chorus", "chorus", false), [0..6, 7..13]);
    assert_eq!(
        spans("Chorus chorus", "chorus", true).first(),
        Some(&(7..13))
    );
    assert_eq!(spans("Über über", "ÜBER", false), [0..5, 6..11]);
    // Lowercase İ is longer than the original. The range still fits it.
    assert_eq!(spans("İx X", "x", false), [2..3, 4..5]);
    assert_eq!(spans("aaa", "aa", false), std::slice::from_ref(&(0..2)));
    assert!(spans("a", "", false).is_empty());
}
#[test]
fn the_count_is_what_gets_replaced() -> Result<()> {
    let mut p = Project::default();
    let mut t = Track::new("Night lead", Sound::Keys);
    let mut c = Clip::new("night NIGHT", 8., 4.);
    c.add(66, 0., 1., 0.8);
    c.add(66, 1., 1., 0.8);
    t.clips.push(c);
    p.tracks = vec![t];
    let hits = find_text(&p, "night", false);
    assert_eq!(hits.iter().map(|h| h.count).collect::<Vec<_>>(), [1, 2]);
    assert_eq!((hits[0].beat, hits[1].clip), (8., Some(0)));
    assert_eq!(find_text(&p, "night", true).len(), 1);
    let said = replace_text(&mut p, "night", "Day", false)?;
    assert!(said == "Replaced 3", "{said}");
    assert_eq!(p.tracks[0].name, "Day lead");
    assert_eq!(p.tracks[0].clips[0].name, "Day Day");
    assert_eq!(find_pitch(&p, 66)[0].count, 2);
    assert!(replace_pitch(&mut p, 66, 67)? == "Replaced 2");
    assert!(find_pitch(&p, 66).is_empty());
    Ok(())
}
