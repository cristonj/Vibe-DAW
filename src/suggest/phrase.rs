//! Continue melodies, bass lines and chord parts across several bars.
use super::{
    harmony::{Chord, Scale, chords, fold, forecast, lead},
    *,
};

/// Everything the pitched generators read, indexed by song bar.
struct Phrase<'a> {
    at: &'a Place<'a>,
    bars: Vec<Vec<Note>>,
    chords: Vec<Option<Chord>>,
    /// Harmony is also carried by another track, or this part spells chords.
    backed: bool,
    poly: bool,
    scale: Option<Scale>,
}

pub(super) fn ideas(at: &Place) -> Vec<Suggestion> {
    let mut out = vec![];
    let chord = complete_chord(at);
    let targets: Vec<Bar> = at
        .bars
        .iter()
        .copied()
        // A sliver after the last note of a bar is not an invitation.
        .filter(|b| !b.used && b.end - b.from >= 0.24)
        .collect();
    let Some(&first) = targets.first() else {
        return chord.into_iter().collect();
    };
    let last = targets[targets.len() - 1].index;
    let mut bars = by_bar(at.p, at.source(), last + 1);
    // Later clips on the track are not history.
    for list in &mut bars[first.index + 1..] {
        list.clear();
    }
    // One note is a starting point, not yet a rhythm.
    if bars.iter().map(Vec::len).sum::<usize>() < 2 {
        return part::ideas(at, &targets);
    }
    let count = (at.p.meter.bar_before(at.p.beats()) as usize)
        .max(last + 1)
        .min(4096);
    let harmony = chords(at.p, count, None);
    let others = chords(at.p, count, Some(at.track));
    let onsets: Vec<_> = bars.iter().flatten().collect();
    let stacked = onsets
        .windows(2)
        .filter(|w| (w[1].start - w[0].start).abs() < TIGHT)
        .count();
    let poly = stacked * 3 > onsets.len();
    let bass = at.source().sound == Sound::Bass;
    let backed = poly
        || bass
        || others[first.index.saturating_sub(8).min(count)..first.index.min(count)]
            .iter()
            .any(Option::is_some);
    let m = Phrase {
        at,
        bars,
        chords: harmony,
        backed,
        poly,
        scale: Scale::parse(at.p.key_at(at.clip().start + at.cursor)),
    };
    let alone = targets.len() == 1 && first.from > first.start + TIGHT;
    out.extend(m.recall(&targets));
    out.extend(m.develop(&targets, 0, Shape::Plain));
    if poly {
        out.extend(m.develop(&targets, 1, Shape::Plain));
        out.extend(m.develop(&targets, 2, Shape::Plain));
        out.extend(m.develop(&targets, 0, Shape::Rise));
        out.extend(m.develop(&targets, 0, Shape::Broken));
    } else if bass {
        out.extend(m.neural(&targets));
        out.extend(m.develop(&targets, 0, Shape::Walk));
        out.extend(m.develop(&targets, 1, Shape::Plain));
    } else {
        out.extend(m.neural(&targets));
        out.extend(m.develop(&targets, 0, Shape::Answer));
        out.extend(m.develop(&targets, 0, Shape::Climb));
    }
    if let Some(c) = chord {
        // Two held notes with no earlier phrase are an unfinished chord. Later
        // in a part the next bars are the better first offer.
        let started = m.bars[..first.index].iter().any(|b| !b.is_empty()) && !alone;
        out.insert(if started { out.len().min(2) } else { 0 }, c);
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Plain,
    Answer,
    Climb,
    Walk,
    Rise,
    Broken,
}

impl Phrase<'_> {
    /// Neural phrase continuation guided by the embedded offline MelodyNet.
    fn neural(&self, targets: &[Bar]) -> Option<Suggestion> {
        let first = targets[0];
        let last = targets[targets.len() - 1];
        let origin = self.origin(first.index);
        let begun = first.from > first.start + TIGHT && !self.bars[first.index].is_empty();
        let at = first.index + usize::from(begun);
        let plan = forecast(
            &self.chords,
            self.scale.filter(|_| self.backed),
            origin,
            at,
            last.index + 1 - at,
            0,
        )?;
        let role = match self.at.source().sound {
            Sound::Bass => 1,
            Sound::Keys | Sound::Pad => 2,
            Sound::Pluck => 3,
            _ => 0,
        };
        let history: Vec<Note> = self.bars[..=first.index]
            .iter()
            .flatten()
            .copied()
            .collect();
        let mut last_pitch = history.last()?.pitch as i32;
        let (lo, hi) = if role == 1 { (28, 55) } else { (52, 84) };
        let mut last_ints = [0i32; 4];
        for (slot, w) in history.windows(2).rev().take(4).enumerate() {
            last_ints[3 - slot] = w[1].pitch as i32 - w[0].pitch as i32;
        }
        let mut prev_onsets = [0.0f32; 16];
        let seed_bar = self.bars[..=first.index]
            .iter()
            .rev()
            .find(|b| !b.is_empty());
        if let Some(sb) = seed_bar {
            for n in sb {
                let s = ((n.start * 4.0).round() as usize).min(15);
                prev_onsets[s] = 1.0;
            }
        }
        let scale_root = self.scale.map_or(0, |s| s.degree(0).map_or(0, |_| 0));
        let _ = scale_root;
        let is_minor = self
            .at
            .p
            .key_at(self.at.clip().start + self.at.cursor)
            .to_lowercase()
            .contains("min");
        let mut out = vec![];
        for (idx, target) in targets.iter().enumerate() {
            let start = self.at.p.meter.bar_start(target.index as u32 + 1);
            let offset = start - self.at.clip().start;
            let from = (target.from - offset).max(0.0);
            let end = (target.end - offset).max(from);
            let cur_ch = plan.get(target.index).copied().flatten();
            let nxt_ch = plan.get(target.index + 1).copied().flatten();
            let to_rel = |c: Option<Chord>| c.map(|c| (c.root % 12, c.third == 3));
            let reg = ((last_pitch - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0);
            let closes = self.at.closes_phrase(target.index);
            let pred = super::model::predict_melody(
                to_rel(cur_ch),
                to_rel(nxt_ch),
                &prev_onsets,
                last_ints,
                reg,
                is_minor,
                target.index.saturating_sub(origin),
                closes,
                role,
            );
            let mut steps: Vec<usize> = (0..16)
                .filter(|&s| pred.onsets[s] >= 0.48)
                .filter(|&s| {
                    let b = s as f32 * 0.25;
                    b >= from - 1e-3 && b < end - MIN_NOTE_BEATS
                })
                .collect();
            if steps.is_empty() && from < end - MIN_NOTE_BEATS {
                steps.push(((from * 4.0).ceil() as usize).min(15));
            }
            let mut bar_onsets = [0.0f32; 16];
            for (k, &s) in steps.iter().enumerate() {
                bar_onsets[s] = 1.0;
                let beat = s as f32 * 0.25;
                let next_beat = steps
                    .get(k + 1)
                    .map_or(end, |&ns| (ns as f32 * 0.25).min(end));
                let dur = pred.duration.min(next_beat - beat).max(MIN_NOTE_BEATS);
                let delta = pred.intervals.get((idx + k) % 3).map_or(0, |&(d, _)| d);
                let mut p = (last_pitch + delta).clamp(lo, hi);
                // Strong beats snap to chord tones; weak beats snap to the active scale.
                if s % 4 == 0 {
                    if let Some(ch) = cur_ch {
                        p = ch.nearest(p).clamp(lo, hi);
                    }
                } else if let Some(sc) = self.scale {
                    p = sc.snap(p).clamp(lo, hi);
                }
                let vel = (pred.velocity + if s % 4 == 0 { 0.06 } else { -0.04 }).clamp(0.42, 0.95);
                out.push(Note::new(fold(p), beat + offset, dur, vel));
                last_ints.rotate_left(1);
                last_ints[3] = p - last_pitch;
                last_pitch = p;
            }
            if !steps.is_empty() {
                prev_onsets = bar_onsets;
            }
        }
        Suggestion::notes("Melodic answer", self.at, out)
    }

    /// Repeat the phrase's rhythm on the coming chords and close the last bar.
    fn develop(&self, targets: &[Bar], variant: usize, shape: Shape) -> Option<Suggestion> {
        let first = targets[0];
        let last = targets[targets.len() - 1];
        let origin = self.origin(first.index);
        // The bar being written has its own chord. Predict from the next one.
        let begun = first.from > first.start + TIGHT && !self.bars[first.index].is_empty();
        let at = first.index + usize::from(begun);
        let mut plan = forecast(
            &self.chords,
            self.scale.filter(|_| self.backed),
            origin,
            at,
            last.index + 1 - at,
            variant,
        )?;
        if !self.backed {
            plan.fill(None);
        }
        let mut bars = self.bars.clone();
        let mut out = vec![];
        for (i, target) in targets.iter().enumerate() {
            let start = self.at.p.meter.bar_start(target.index as u32 + 1);
            let sig = self.at.p.meter.signature_at(start);
            // The bar line can sit before a clip that starts inside the bar.
            let offset = start - self.at.clip().start;
            let from = target.from - offset;
            let end = target.end - offset;
            let mut made = if let Some(back) = period(&bars, target.index, false).filter(|k| {
                let q = self.at.p.meter.bar_start((target.index - k) as u32 + 1);
                self.at.p.meter.signature_at(q) == sig
            }) {
                let source = target.index - back;
                self.fit(
                    &bars[source],
                    plan.get(source).copied().flatten(),
                    plan.get(target.index).copied().flatten(),
                )
            } else if i == 0 && begun {
                cell(&bars[target.index], from, end, sig.unit())
            } else {
                return None;
            };
            made.retain(|n| n.start >= from - 1e-3 && n.start < end - MIN_NOTE_BEATS);
            match shape {
                Shape::Answer if (target.index - origin) % 2 == 1 || targets.len() == 1 => {
                    self.mirror(&mut made, plan.get(target.index).copied().flatten())
                }
                Shape::Climb => self.shift(&mut made, i as i32 + 1),
                Shape::Rise => invert(&mut made),
                Shape::Broken => made = broken(&made, end, sig.unit()),
                Shape::Walk => self.walk(
                    &mut made,
                    plan.get(target.index + 1)
                        .copied()
                        .flatten()
                        .filter(|c| plan[target.index] != Some(*c)),
                    end,
                    sig.unit(),
                ),
                _ => {}
            }
            if !self.poly
                && self.at.source().sound != Sound::Bass
                && targets.len() > 1
                && i + 1 == targets.len()
                && self.at.closes_phrase(target.index)
            {
                self.resolve(&mut made, plan.get(target.index).copied().flatten(), end);
            }
            let list = &mut bars[target.index];
            for n in made {
                list.push(n);
                let mut n = n;
                n.start += offset;
                out.push(n);
            }
            list.sort_by(|a, b| a.start.total_cmp(&b.start));
        }
        if !self.poly {
            self.untangle(&mut out);
        }
        let title = match shape {
            Shape::Answer => "Answer".into(),
            Shape::Climb => "Climb".into(),
            Shape::Walk => "Walk into each chord".into(),
            Shape::Rise => "Rising voicings".into(),
            Shape::Broken => "Broken chords".into(),
            Shape::Plain => self.name(&plan, targets),
        };
        Suggestion::notes(title, self.at, out)
    }

    /// First bar of the current run of music, so a phrase that starts late in a
    /// clip still counts its own four bars.
    fn origin(&self, at: usize) -> usize {
        let clip = self.at.origin();
        if self.bars[..at].iter().skip(clip).any(|b| !b.is_empty()) {
            clip
        } else {
            // A blank clip continues the four-bar grid of the material before it.
            let first = self.bars.iter().position(|b| !b.is_empty()).unwrap_or(at);
            first.min(clip)
        }
    }

    /// Name the coming chords when they actually move.
    fn name(&self, plan: &[Option<Chord>], targets: &[Bar]) -> String {
        let mut names: Vec<String> = vec![];
        for t in targets {
            if let Some(c) = plan.get(t.index).copied().flatten() {
                let name = c.name(self.scale);
                if names.last() != Some(&name) {
                    names.push(name);
                }
            }
        }
        // A detected chord in a lone melody or a static vamp says little.
        if !self.backed || names.len() < 2 {
            return "Continue".into();
        }
        let more = names.len() > 4;
        names.truncate(4);
        format!("{}{}", names.join(" "), if more { " …" } else { "" })
    }

    fn fit(&self, source: &[Note], from: Option<Chord>, to: Option<Chord>) -> Vec<Note> {
        let mut out = source.to_vec();
        let (Some(from), Some(to)) = (from, to) else {
            return out;
        };
        let mut i = 0;
        while i < out.len() {
            let mut j = i + 1;
            while j < out.len() && out[j].start - out[j - 1].start < TIGHT {
                j += 1;
            }
            // Strums arrive in playing order. Voice them from low to high.
            let mut order: Vec<_> = (i..j).collect();
            order.sort_by_key(|&k| out[k].pitch);
            let pitches: Vec<_> = order.iter().map(|&k| out[k].pitch).collect();
            for (k, p) in order.into_iter().zip(lead(&pitches, from, to, self.scale)) {
                out[k].pitch = p;
            }
            i = j;
        }
        out
    }

    /// Turn the line upside down inside the scale and land strong beats on the chord.
    fn mirror(&self, notes: &mut [Note], chord: Option<Chord>) {
        let Some(axis) = notes.first().map(|n| i32::from(n.pitch)) else {
            return;
        };
        for n in notes {
            let p = i32::from(n.pitch);
            let mut p = match self.scale {
                Some(s) => s.step(axis, -s.distance(axis, p)),
                None => 2 * axis - p,
            };
            if let Some(c) = chord
                && n.start.fract() < TIGHT
                && n.duration >= 0.5
            {
                p = c.nearest(p);
            }
            n.pitch = fold(p);
        }
    }

    fn shift(&self, notes: &mut [Note], by: i32) {
        for n in notes {
            let p = i32::from(n.pitch);
            n.pitch = fold(match self.scale {
                Some(s) => s.step(p, by.min(4)),
                None => p + by.min(4) * 2,
            });
        }
    }

    /// Replace the end of the bar with a scale step into the next root.
    fn walk(&self, notes: &mut Vec<Note>, next: Option<Chord>, end: f32, unit: f32) {
        let (Some(next), Some(last)) = (next, notes.last().copied()) else {
            return;
        };
        let target = harmony::place(next.root, i32::from(last.pitch));
        let from = i32::from(last.pitch);
        let up = target >= from;
        let step = |n: i32| match self.scale {
            Some(s) => s.step(target, if up { -n } else { n }),
            None => target + if up { -n } else { n },
        };
        let size = (unit / 2.).max(0.25);
        for k in [2, 1] {
            let start = end - size * k as f32;
            notes.retain(|n| n.start < start - 1e-3 || start < 0.);
            if let Some(n) = notes.last_mut() {
                n.duration = n.duration.min(start - n.start);
            }
            if start >= 0. {
                notes.push(Note::new(
                    fold(step(k)),
                    start,
                    size * 0.9,
                    last.velocity * if k == 1 { 0.95 } else { 0.85 },
                ));
            }
        }
    }

    /// End a phrase on a held, stable note.
    fn resolve(&self, notes: &mut Vec<Note>, chord: Option<Chord>, end: f32) {
        if notes.len() > 2 {
            notes.retain(|n| n.start < end * 0.8);
        }
        let Some(n) = notes.last_mut() else { return };
        let p = i32::from(n.pitch);
        n.pitch = fold(match (chord, self.scale) {
            (Some(c), _) => c.nearest(p),
            (None, Some(s)) => s.chord(0, false).nearest(p),
            _ => p,
        });
        n.duration = (end - n.start).min(2.).max(n.duration);
    }

    /// A single line never overlaps itself.
    fn untangle(&self, notes: &mut [Note]) {
        let mono = self.at.clip().notes.iter().all(|a| {
            self.at.clip().notes.iter().all(|b| {
                std::ptr::eq(a, b)
                    || a.start + a.duration <= b.start + TIGHT
                    || b.start + b.duration <= a.start + TIGHT
            })
        });
        if !mono || self.at.clip().notes.len() > 2000 {
            return;
        }
        for i in 1..notes.len() {
            let next = notes[i].start;
            let n = &mut notes[i - 1];
            if next > n.start {
                n.duration = n.duration.min(next - n.start);
            }
        }
    }

    /// Continue the way the song did after a similar bar elsewhere, on this
    /// track or on another track with the same sound.
    fn recall(&self, targets: &[Bar]) -> Option<Suggestion> {
        let p = self.at.p;
        let first = targets[0];
        if first.from > first.start + TIGHT || first.index == 0 {
            return None;
        }
        let model = &self.bars[first.index - 1];
        if model.len() < 3 {
            return None;
        }
        let end = (p.meter.bar_before(p.beats()) as usize).min(4096);
        let mut best: Option<(f32, usize, usize)> = None;
        let mut sources = vec![];
        for (i, t) in p.tracks.iter().enumerate() {
            if i != self.at.track && (t.sound != self.at.source().sound || t.mute) {
                continue;
            }
            let bars = by_bar(p, t, end);
            for b in 0..end.saturating_sub(targets.len()) {
                let near = i == self.at.track && b + 1 >= first.index.saturating_sub(targets.len());
                let follows = bars[b + 1..=b + targets.len()]
                    .iter()
                    .filter(|x| !x.is_empty());
                if near && b < first.index + targets.len() || follows.count() * 2 < targets.len() {
                    continue;
                }
                let score =
                    alike(model, &bars[b], false) * 0.6 + alike(model, &bars[b], true) * 0.4;
                if score >= 0.78 && best.is_none_or(|(s, ..)| score > s + 0.02) {
                    best = Some((score, sources.len(), b));
                }
            }
            sources.push((i, bars));
        }
        let (_, s, from) = best?;
        let (track, bars) = &sources[s];
        let mut out = vec![];
        for (k, target) in targets.iter().enumerate() {
            let source = from + 1 + k;
            let a = p.meter.bar_start(source as u32 + 1);
            let b = p.meter.bar_start(target.index as u32 + 1);
            if p.meter.signature_at(a) != p.meter.signature_at(b) {
                return None;
            }
            // Follow harmony that is already written there, or copy it as played.
            let known = self.chords.get(source).copied().flatten();
            let to = self.chords.get(target.index).copied().flatten();
            for mut n in self.fit(&bars[source], known, to.filter(|_| self.backed)) {
                n.start += b - self.at.clip().start;
                out.push(n);
            }
        }
        let place = if *track == self.at.track {
            format!("As in bar {}", from + 2)
        } else {
            format!("As in {}", p.tracks[*track].name)
        };
        Suggestion::notes(place, self.at, out)
    }
}

/// Index ranges of notes struck together.
fn strikes(notes: &[Note]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = vec![];
    for i in 0..notes.len() {
        match out.last_mut() {
            Some(r) if notes[i].start - notes[i - 1].start < TIGHT => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// Move the lowest voice of each chord up an octave. Later bars build on
/// earlier ones, so the part keeps opening upward.
fn invert(notes: &mut [Note]) {
    for r in strikes(notes) {
        let chord = &mut notes[r];
        if chord.len() > 2
            && let Some(n) = chord.iter_mut().min_by_key(|n| n.pitch)
            && n.pitch < 72
        {
            n.pitch += 12;
        }
    }
}

/// Play held chords one note at a time, up and back down.
fn broken(notes: &[Note], end: f32, unit: f32) -> Vec<Note> {
    let step = unit / 2.;
    let mut out = vec![];
    for r in strikes(notes) {
        let mut chord = notes[r].to_vec();
        let held = chord.iter().map(|n| n.duration).fold(0., f32::max);
        if chord.len() < 3 || held < step * 3. {
            out.extend(chord);
            continue;
        }
        chord.sort_by_key(|n| n.pitch);
        let top = chord.len() - 1;
        let start = chord.iter().map(|n| n.start).fold(f32::MAX, f32::min);
        let count = ((held.min(end - start) / step).round() as usize).max(3);
        for k in 0..count {
            let turn = k % (top * 2);
            let mut n = chord[if turn > top { top * 2 - turn } else { turn }];
            n.start = start + k as f32 * step;
            n.duration = step * 0.95;
            n.velocity *= if k % 2 == 0 { 1. } else { 0.86 };
            out.push(n);
        }
    }
    out
}

/// Finish the first bar of an idea by repeating its opening cell.
fn cell(written: &[Note], from: f32, end: f32, unit: f32) -> Vec<Note> {
    let size = (((from - 1e-3) / unit).ceil() * unit).max(unit);
    let mut out = vec![];
    let mut shift = size;
    while shift < end {
        for n in written.iter().filter(|n| n.start < size) {
            let mut n = *n;
            n.start += shift;
            out.push(n);
        }
        shift += size;
    }
    out
}

/// Add the missing third or fifth to two notes struck together at the cursor.
fn complete_chord(at: &Place) -> Option<Suggestion> {
    let clip = at.clip();
    let mut chord: Vec<_> = clip
        .notes
        .iter()
        .filter(|n| (n.start - at.cursor).abs() < 0.001)
        .collect();
    if chord.len() != 2 {
        return None;
    }
    chord.sort_by_key(|n| n.pitch);
    let scale = Scale::parse(at.p.key_at(clip.start + at.cursor))?;
    let (low, high) = (chord[0], chord[1]);
    let triad = scale.chord(scale.degree(low.pitch % 12)?, false);
    let pitch = match high.pitch - low.pitch {
        i if i == triad.third => low.pitch + triad.fifth,
        i if i == triad.fifth => low.pitch + triad.third,
        _ => return None,
    };
    let mut out = vec![];
    if pitch < 128 {
        let n = Note::new(
            pitch,
            low.start,
            low.duration.min(high.duration),
            low.velocity,
        );
        insert(clip, &mut out, n, clip.length);
    }
    (!out.is_empty()).then(|| Suggestion {
        title: format!("Complete {}", triad.name(Some(scale))),
        notes: Some(Notes {
            track: at.track,
            clip: at.index,
            notes: out,
            length: clip.length,
        }),
        ..Default::default()
    })
}
