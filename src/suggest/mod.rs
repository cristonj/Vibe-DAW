//! Musical continuations built from the song itself. Every function is a pure,
//! offline read of one project snapshot. The caller owns scheduling, revision
//! checks and applying the result.
use crate::model::{Clip, Cue, MAX_BEATS, MIN_NOTE_BEATS, Note, Project, Sound, Track};

mod arrangement;
mod groove;
mod harmony;
mod lyrics;
mod model;
mod part;
mod phrase;
mod phrasebook;
mod rhyme;

pub use arrangement::sections;
pub use lyrics::lyric;

/// The most alternatives offered for one edit.
pub const MAX_IDEAS: usize = 4;
/// Blank bars filled in one go inside an existing clip.
const REACH: u32 = 8;
/// Two onsets this close belong to the same strum or hit.
const TIGHT: f32 = 0.06;

/// Additions only. Nothing here can replace or remove what is already written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suggestion {
    pub title: String,
    pub notes: Option<Notes>,
    pub clips: Vec<(usize, Clip)>,
    /// Suffixes for existing lyric cues. The first belongs to the caret.
    pub text: Vec<(usize, String)>,
    pub cues: Vec<Cue>,
}

/// Clip-relative notes. `length` is the clip length needed to hold them.
#[derive(Clone, Debug, PartialEq)]
pub struct Notes {
    pub track: usize,
    pub clip: usize,
    pub notes: Vec<Note>,
    pub length: f32,
}

impl Suggestion {
    fn notes(title: impl Into<String>, at: &Place, notes: Vec<Note>) -> Option<Self> {
        let clip = at.clip();
        let mut kept: Vec<Note> = vec![];
        for n in notes {
            insert(clip, &mut kept, n, at.end());
        }
        kept.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
        let last = kept.last()?.start;
        // Grow by whole bars, and only as far as the last bar that gets a note.
        let length = at
            .bars
            .iter()
            .map(|b| b.end)
            .find(|&end| end > last)
            .unwrap_or(clip.length)
            .max(clip.length);
        Some(Self {
            title: title.into(),
            notes: Some(Notes {
                track: at.track,
                clip: at.index,
                notes: kept,
                length,
            }),
            ..Default::default()
        })
    }

    /// Whole or partial bars covered, for the preview label.
    pub fn bars(&self, p: &Project) -> u32 {
        let mut range: Option<(f32, f32)> = None;
        let mut add = |a: f32, b: f32| {
            range = Some(range.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
        };
        if let Some(n) = &self.notes
            && let Some(c) = p.tracks.get(n.track).and_then(|t| t.clips.get(n.clip))
        {
            for x in &n.notes {
                add(c.start + x.start, c.start + x.start + MIN_NOTE_BEATS);
            }
        }
        for (_, c) in &self.clips {
            add(c.start, c.end());
        }
        range.map_or(0, |(a, b)| p.meter.bar_before(b) + 1 - p.meter.bar_at(a))
    }
}

/// Continue the clip being edited from a clip-relative beat. `edited` is the
/// pitch or drum lane that was just written.
pub fn notes(p: &Project, t: usize, c: usize, cursor: f32, edited: Option<u8>) -> Vec<Suggestion> {
    let Some(at) = Place::find(p, t, c, cursor) else {
        return vec![];
    };
    let mut ideas = if at.source().sound == Sound::Drums {
        groove::ideas(&at, edited)
    } else {
        phrase::ideas(&at)
    };
    let echo = edited.and_then(|pitch| echo(&at, pitch));
    ideas.extend(echo);
    finish(ideas)
}

fn finish(ideas: Vec<Suggestion>) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = vec![];
    for idea in ideas {
        let same = |a: &Suggestion| {
            a.notes == idea.notes
                && a.text == idea.text
                && a.clips.len() == idea.clips.len()
                && a.clips
                    .iter()
                    .zip(&idea.clips)
                    .all(|(x, y)| x.0 == y.0 && x.1.start == y.1.start && x.1.notes == y.1.notes)
                && a.cues.len() == idea.cues.len()
                && a.cues.iter().zip(&idea.cues).all(|(x, y)| x.text == y.text)
        };
        if out.len() < MAX_IDEAS && !out.iter().any(same) {
            out.push(idea);
        }
    }
    out
}

/// One bar that may receive notes, in clip-relative beats.
#[derive(Clone, Copy, Debug)]
struct Bar {
    /// Zero-based bar in the song.
    index: usize,
    start: f32,
    end: f32,
    /// Nothing is written before this point.
    from: f32,
    /// The bar already holds material from the clip.
    used: bool,
}

/// The edit position plus the run of bars a continuation can reach.
struct Place<'a> {
    p: &'a Project,
    track: usize,
    index: usize,
    cursor: f32,
    bars: Vec<Bar>,
}

impl<'a> Place<'a> {
    fn find(p: &'a Project, track: usize, index: usize, cursor: f32) -> Option<Self> {
        let t = p.tracks.get(track)?;
        let clip = t.clips.get(index)?;
        if t.sound == Sound::Audio
            || t.bus
            || clip.sample.is_some()
            || !(0.0..=clip.length).contains(&cursor)
        {
            return None;
        }
        let drums = t.sound == Sound::Drums;
        // A looped or linked clip repeats or shares its contents. Its length is
        // a separate decision, so only ever fill what is already there.
        let free = if clip.link.is_some() || clip.loop_region.is_some() {
            clip.end()
        } else {
            t.clips
                .iter()
                .enumerate()
                .filter(|(i, c)| *i != index && c.start >= clip.end())
                .map(|(_, c)| c.start)
                .fold(MAX_BEATS, f32::min)
        };
        let meter = &p.meter;
        let first = meter.bar_at((clip.start + cursor).min(MAX_BEATS - MIN_NOTE_BEATS));
        let written = meter.bar_before(clip.end()) + 1 - meter.bar_at(clip.start);
        let last = meter.bar_before(clip.end());
        let bar = |b: u32, end: f32| {
            let start = (meter.bar_start(b) - clip.start).max(0.);
            let end = (meter.bar_end(b).min(end) - clip.start).max(start);
            let mut from = start;
            if b == first {
                from = cursor;
                if !drums {
                    // Resume after the note just placed, not on top of it.
                    for n in &clip.notes {
                        if (n.start - cursor).abs() < TIGHT {
                            from = from.max(n.start + n.duration);
                        }
                    }
                }
            }
            let used = clip.notes.iter().any(|n| {
                n.start < end && n.start + n.duration.min(clip.length) > from + TIGHT / 2.
            });
            Bar {
                index: b as usize - 1,
                start,
                end,
                from: from.min(end),
                used,
            }
        };
        let mut bars = vec![];
        if cursor < clip.length {
            bars.push(bar(first, clip.end()));
        }
        for b in first + bars.len() as u32..=last.min(first + REACH) {
            let next = bar(b, clip.end());
            if next.used {
                break;
            }
            bars.push(next);
        }
        // With blank bars left, finish those first. Otherwise round a short idea
        // out to four bars, and add another four to a longer one.
        let reached = bars.last().is_none_or(|b| b.index + 1 == last as usize);
        let blank = bars.iter().skip(1).any(|b| !b.used);
        if reached && !blank {
            // A clip that stops inside a bar finishes that bar first.
            let line = meter.bar_end(last);
            if line <= free
                && let Some(b) = bars.last_mut()
            {
                b.end = line - clip.start;
            }
            let extra = if written < 4 { 4 - written } else { 4 };
            for b in last + 1..=last + extra {
                if meter.bar_end(b) > free || meter.bar_start(b) >= MAX_BEATS {
                    break;
                }
                bars.push(bar(b, MAX_BEATS));
            }
        }
        Some(Self {
            p,
            track,
            index,
            cursor,
            bars,
        })
    }
    fn source(&self) -> &'a Track {
        &self.p.tracks[self.track]
    }
    fn clip(&self) -> &'a Clip {
        &self.source().clips[self.index]
    }
    fn end(&self) -> f32 {
        self.bars.last().map_or(self.clip().length, |b| b.end)
    }
    /// First bar of the clip, which anchors its four-bar phrases.
    fn origin(&self) -> usize {
        self.p.meter.bar_at(self.clip().start) as usize - 1
    }
    fn closes_phrase(&self, bar: usize) -> bool {
        let next = self.p.meter.bar_end(bar as u32 + 1);
        (bar + 1).saturating_sub(self.origin()).is_multiple_of(4)
            || self
                .p
                .cues
                .iter()
                .any(|q| !q.lyric && (q.start - next).abs() < 0.001)
    }
}

/// The track's own music, one entry per song bar with bar-relative starts.
fn by_bar(p: &Project, t: &Track, bars: usize) -> Vec<Vec<Note>> {
    let mut out = vec![vec![]; bars];
    for c in t.clips.iter().filter(|c| !c.muted) {
        for n in c.notes.iter().filter(|n| n.start < c.length) {
            let at = c.start + n.start;
            let bar = p.meter.bar_at(at);
            if let Some(list) = out.get_mut(bar as usize - 1) {
                let mut n = *n;
                n.duration = n.duration.min(c.end() - at);
                n.start = at - p.meter.bar_start(bar);
                list.push(n);
            }
        }
    }
    for list in &mut out {
        list.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    }
    out
}

/// Shared onsets as an F1 score, optionally counting pitch.
fn alike(a: &[Note], b: &[Note], pitch: bool) -> f32 {
    if a.is_empty() && b.is_empty() {
        return 1.;
    }
    let hits = a
        .iter()
        .filter(|x| {
            b.iter()
                .any(|y| (x.start - y.start).abs() < TIGHT && (!pitch || x.pitch == y.pitch))
        })
        .count();
    2. * hits.min(b.len()) as f32 / (a.len() + b.len()) as f32
}

/// How many bars back to look for the next one. Longer phrases keep their
/// question, answer and turnaround in order.
fn period(bars: &[Vec<Note>], at: usize, pitch: bool) -> Option<usize> {
    let first = (at.saturating_sub(16)..at).find(|&b| !bars[b].is_empty())?;
    let depth = at - first;
    if depth >= 12 {
        let score = |p: usize| {
            (at - 4..at)
                .map(|b| alike(&bars[b], &bars[b - p], pitch))
                .sum::<f32>()
        };
        return Some(if score(8) > score(4) + 0.6 { 8 } else { 4 });
    }
    let p = match depth {
        1 => 1,
        2 | 3 => 2,
        _ => 4,
    };
    // A rest is part of a phrase, but an empty source for the very next bar is not.
    (1..=p)
        .rev()
        .find(|&k| p % k == 0 && !bars[at - k].is_empty())
        .or_else(|| (1..=depth).find(|&k| !bars[at - k].is_empty()))
}

/// Copy the last edit to every other bar that matched before it was made.
fn echo(at: &Place, pitch: u8) -> Option<Suggestion> {
    let clip = at.clip();
    let meter = &at.p.meter;
    let edit = *clip
        .notes
        .iter()
        .find(|n| n.pitch == pitch && (n.start - at.cursor).abs() < 0.001)?;
    let first = meter.bar_at(clip.start) as usize - 1;
    let last = meter.bar_before(clip.end()) as usize;
    let mut one = at.source().clone();
    one.clips = vec![clip.clone()].into();
    let bars = by_bar(at.p, &one, last);
    let here = meter.bar_at(clip.start + edit.start) as usize - 1;
    let offset = clip.start + edit.start - meter.bar_start(here as u32 + 1);
    let mut model = bars[here].clone();
    model.retain(|n| n.pitch != pitch || (n.start - offset).abs() >= TIGHT);
    if model.len() < 2 {
        return None;
    }
    let mut out = vec![];
    for (b, notes) in bars.iter().enumerate().skip(first) {
        let start = meter.bar_start(b as u32 + 1);
        if b == here
            || meter.signature_at(start) != meter.signature_at(clip.start + edit.start)
            || alike(&model, notes, true) < 0.85
        {
            continue;
        }
        let mut n = edit;
        n.start = start - clip.start + offset;
        if n.start >= 0. {
            insert(clip, &mut out, n, clip.length);
        }
    }
    let title = match out.len() {
        0 => return None,
        1 => "Match the other bar".to_owned(),
        n => format!("Match {n} other bars"),
    };
    Some(Suggestion {
        title,
        notes: Some(Notes {
            track: at.track,
            clip: at.index,
            notes: out,
            length: clip.length,
        }),
        ..Default::default()
    })
}

/// Keep a note only where nothing explicit or already suggested sounds.
fn insert(clip: &Clip, out: &mut Vec<Note>, mut n: Note, end: f32) {
    n.duration = n.duration.min(end - n.start);
    if n.start >= 0.
        && n.duration >= MIN_NOTE_BEATS
        && !clip.notes.iter().chain(out.iter()).any(|a| {
            a.pitch == n.pitch && a.start < n.start + n.duration && n.start < a.start + a.duration
        })
    {
        out.push(n)
    }
}

#[cfg(test)]
mod tests;
