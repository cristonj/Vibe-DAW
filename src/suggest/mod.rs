//! Read-only previews. The caller owns selection and revision checks.
use crate::model::{Clip, MIN_NOTE_BEATS, Note, Project, Sound};
mod arrangement;
pub use arrangement::{LastAction, suggest_arrangement};

#[derive(Debug, PartialEq)]
pub enum Suggestion {
    Add(usize, usize, Vec<Note>),
    Append(usize, String),
    Clips(Vec<(usize, Clip)>),
    Label(crate::model::Cue),
}

/// Continue the entire kit from a clip-relative quarter-note position.
pub fn suggest_drum_steps(p: &Project, t: usize, c: usize, cursor: f32) -> Option<Suggestion> {
    suggest_drum_lane(p, t, c, cursor, None)
}

/// Restrict the continuation to the selected MIDI pitch when present.
pub fn suggest_drum_lane(
    p: &Project,
    t: usize,
    c: usize,
    cursor: f32,
    lane: Option<u8>,
) -> Option<Suggestion> {
    let track = p.tracks.get(t)?;
    if track.sound != Sound::Drums {
        return None;
    }
    let clip = track.clips.get(c)?;
    let (start, end, width) = window(p, clip, cursor)?;
    let mut out = Vec::new();
    for n in clip.notes.iter().filter(|n| {
        lane.is_none_or(|pitch| pitch == n.pitch) && n.start >= start - width && n.start < start
    }) {
        let mut hit = *n;
        hit.start += width;
        if hit.start >= cursor {
            insert(clip, &mut out, hit, end);
        }
    }
    // A quiet pickup on a lane already used in the phrase.
    if p.cues
        .iter()
        .any(|q| !q.lyric && (q.start - clip.start - end).abs() < 0.001)
        && end - cursor >= 0.25
        && let Some(last) = out.iter().max_by(|a, b| a.start.total_cmp(&b.start))
    {
        let pickup = Note::new(last.pitch, end - 0.25, 0.2, last.velocity * 0.65);
        insert(clip, &mut out, pickup, end);
    }
    preview(t, c, out)
}

fn window(p: &Project, clip: &Clip, cursor: f32) -> Option<(f32, f32, f32)> {
    if !(0.0..clip.length).contains(&cursor) || clip.sample.is_some() {
        return None;
    }
    let bar = p.meter.bar_at(clip.start + cursor);
    if bar > 1
        && p.meter.signature_at(p.meter.bar_start(bar - 1))
            != p.meter.signature_at(clip.start + cursor)
    {
        return None;
    }
    let start = p.meter.bar_start(bar) - clip.start;
    let end = p.meter.bar_end(bar) - clip.start;
    Some((start, end.min(clip.length), end - start))
}

fn insert(clip: &Clip, out: &mut Vec<Note>, mut n: Note, end: f32) {
    n.duration = n.duration.min(end - n.start);
    if n.duration >= MIN_NOTE_BEATS
        && !clip.notes.iter().chain(out.iter()).any(|a| {
            a.pitch == n.pitch && a.start < n.start + n.duration && n.start < a.start + a.duration
        })
    {
        out.push(n)
    }
}

fn preview(t: usize, c: usize, mut notes: Vec<Note>) -> Option<Suggestion> {
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    (!notes.is_empty()).then_some(Suggestion::Add(t, c, notes))
}

fn scale(key: &str) -> Option<(u8, [u8; 7])> {
    let (name, mode) = key.split_once(' ')?;
    let root = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ]
    .iter()
    .position(|&s| s == name)
    .or_else(|| {
        ["Db", "Eb", "Gb", "Ab", "Bb"]
            .iter()
            .position(|&s| s == name)
            .map(|i| [1, 3, 6, 8, 10][i])
    })?;
    Some((
        root as u8,
        match mode {
            "major" => [0, 2, 4, 5, 7, 9, 11],
            "minor" => [0, 2, 3, 5, 7, 8, 10],
            _ => return None,
        },
    ))
}

/// Complete a dyad at the cursor, otherwise continue the previous bar.
pub fn suggest_notes(p: &Project, t: usize, c: usize, cursor: f32) -> Option<Suggestion> {
    let track = p.tracks.get(t)?;
    if matches!(track.sound, Sound::Drums | Sound::Audio) {
        return None;
    }
    let clip = track.clips.get(c)?;
    let (start, end, width) = window(p, clip, cursor)?;
    let mut out = Vec::new();
    let mut chord: Vec<_> = clip.notes.iter().filter(|n| n.start == cursor).collect();
    if chord.len() == 2 {
        chord.sort_by_key(|n| n.pitch);
        let (root, degrees) = scale(&p.key)?;
        let low = chord[0];
        let degree = degrees
            .iter()
            .position(|&d| d == (low.pitch + 12 - root) % 12)?;
        let above = |k: usize| low.pitch + (degrees[(degree + k) % 7] + 12 - degrees[degree]) % 12;
        let pitch = if chord[1].pitch == above(2) {
            above(4)
        } else if chord[1].pitch == above(4) {
            above(2)
        } else {
            return None;
        };
        if pitch <= 127 {
            insert(
                clip,
                &mut out,
                Note::new(
                    pitch,
                    cursor,
                    low.duration.min(chord[1].duration),
                    low.velocity,
                ),
                end,
            )
        }
        return preview(t, c, out);
    }
    let mut history: Vec<_> = clip.notes.iter().filter(|n| n.start < cursor).collect();
    history.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut phrase: Vec<_> = history
        .iter()
        .copied()
        .filter(|n| n.start >= start - width && n.start < start && n.start + width >= cursor)
        .collect();
    let single = history
        .windows(2)
        .all(|pair| pair[1].start - pair[0].start > 0.06);
    // For a short first phrase, predict one more onset at the caret.
    let fallback = phrase.is_empty();
    if fallback && single && history.len() >= 3 {
        phrase.push(*history.last()?)
    }
    for source in phrase {
        let mut n = *source;
        n.start = if fallback {
            cursor
        } else {
            source.start + width
        };
        if single {
            let last = out.last().or_else(|| history.last().copied())?;
            // Most recent matching bigram, restricted to the song key.
            if let Some((root, degrees)) = scale(&p.key)
                && let Some(next) = history.windows(2).rev().find(|pair| {
                    pair[0].pitch == last.pitch
                        && degrees.contains(&((pair[1].pitch + 12 - root) % 12))
                })
            {
                n.pitch = next[1].pitch;
            } else if fallback {
                return None;
            }
            if clip
                .notes
                .iter()
                .chain(out.iter())
                .any(|a| a.start < n.start + n.duration && n.start < a.start + a.duration)
            {
                continue;
            }
        }
        insert(clip, &mut out, n, end);
    }
    preview(t, c, out)
}

/// Append a suffix to the current lyric cue. Never use future cues or markers.
pub fn suggest_lyric(p: &Project, index: usize) -> Option<Suggestion> {
    let cue = p.cues.get(index)?;
    if !cue.lyric {
        return None;
    }
    let (before, prefix) = cue.text.rsplit_once('\n').unwrap_or(("", &cue.text));
    let mut earlier: Vec<_> = p
        .cues
        .iter()
        .filter(|q| q.lyric && q.start < cue.start)
        .collect();
    earlier.sort_by(|a, b| a.start.total_cmp(&b.start));
    let lines: Vec<_> = earlier
        .iter()
        .flat_map(|q| q.text.lines())
        .chain(before.lines())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let previous = *lines.last()?;
    let ending = |s: &str| {
        s.chars()
            .rev()
            .filter(|c| c.is_alphabetic())
            .take(3)
            .collect::<String>()
            .to_lowercase()
    };
    let rhyme = ending(previous);
    let line = lines
        .iter()
        .rev()
        .copied()
        .filter(|s| *s != previous && s.starts_with(prefix) && s.len() > prefix.len())
        .find(|s| !prefix.is_empty() || (rhyme.chars().count() == 3 && ending(s) == rhyme))?;
    let suffix = &line[prefix.len()..];
    (cue.text.len() + suffix.len() <= 4096).then(|| Suggestion::Append(index, suffix.to_owned()))
}

#[cfg(test)]
mod tests;
