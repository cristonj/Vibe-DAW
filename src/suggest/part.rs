//! Write a first part for an empty track from the chords and rhythm around it.
use super::{
    harmony::{Chord, Scale, chords, fold, forecast, place},
    *,
};

struct Setting {
    chords: Vec<Option<Chord>>,
    scale: Option<Scale>,
    /// Bar-relative kick and bass onsets, for parts that lock to them.
    kick: Vec<Vec<f32>>,
    bass: Vec<Vec<f32>>,
    /// Bars where another drum track already plays.
    drums: Vec<bool>,
}

pub(super) fn ideas(at: &Place, targets: &[Bar]) -> Vec<Suggestion> {
    let p = at.p;
    let last = targets.last().map_or(0, |b| b.index);
    let len = (p.meter.bar_before(p.beats()) as usize)
        .max(last + 1)
        .min(4096);
    let mut s = Setting {
        chords: chords(p, len, Some(at.track)),
        scale: Scale::parse(p.key_at(at.clip().start)),
        kick: vec![vec![]; len],
        bass: vec![vec![]; len],
        drums: vec![false; len],
    };
    for (i, t) in p.tracks.iter().enumerate() {
        if i == at.track || t.mute || !matches!(t.sound, Sound::Drums | Sound::Bass) {
            continue;
        }
        for (b, notes) in by_bar(p, t, len).into_iter().enumerate() {
            for n in notes {
                if t.sound == Sound::Bass {
                    s.bass[b].push(n.start);
                } else {
                    s.drums[b] = true;
                    if matches!(n.pitch, 35 | 36) {
                        s.kick[b].push(n.start);
                    }
                }
            }
        }
    }
    let sound = at.source().sound;
    if sound == Sound::Drums {
        return kit(at, targets, &s);
    }
    // Music elsewhere in the song is required. An empty project stays quiet.
    let anything = s.chords.iter().any(Option::is_some)
        || s.kick.iter().any(|k| !k.is_empty())
        || !at.clip().notes.is_empty();
    if !anything {
        return vec![];
    }
    let first = targets[0].index;
    let plan = |variant| {
        forecast(
            &s.chords,
            s.scale,
            at.origin().min(first),
            first,
            last + 1 - first,
            variant,
        )
    };
    (0..3)
        .filter_map(|variant| {
            // Written chords leave nothing to predict. Offer another rhythm instead.
            let plan = plan(variant).or_else(|| plan(0).filter(|_| variant == 1))?;
            write(at, targets, &s, &plan, variant)
        })
        .collect()
}

fn write(
    at: &Place,
    targets: &[Bar],
    s: &Setting,
    plan: &[Option<Chord>],
    variant: usize,
) -> Option<Suggestion> {
    let sound = at.source().sound;
    let mut register = None;
    let mut notes = vec![];
    for (turn, target) in targets.iter().enumerate() {
        let Some(chord) = plan.get(target.index).copied().flatten() else {
            continue;
        };
        let next = plan.get(target.index + 1).copied().flatten();
        let start = at.p.meter.bar_start(target.index as u32 + 1);
        let offset = start - at.clip().start;
        let bar = Frame {
            index: target.index,
            turn,
            end: target.end - offset,
            unit: at.p.meter.signature_at(start).unit(),
        };
        let made = match sound {
            Sound::Bass => bass(s, &bar, chord, next, variant),
            Sound::Pad => pad(&bar, chord, &mut register),
            Sound::Keys => keys(s, &bar, chord, &mut register, variant),
            Sound::Pluck => pluck(&bar, chord, variant),
            _ => motif(s, &bar, chord, variant),
        };
        for mut n in made {
            n.start += offset;
            if n.start >= target.from - 1e-3 && n.start < target.end {
                n.duration = n.duration.min(target.end - n.start);
                notes.push(n);
            }
        }
    }
    let kick = s.kick.iter().any(|k| !k.is_empty());
    let title = match (sound, variant) {
        (Sound::Bass, 0) if kick => "Follow the kick",
        (Sound::Bass, _) => "Root and octave",
        (Sound::Pad, _) => "Hold the chords",
        (Sound::Keys, 0) => "Comp the chords",
        (Sound::Keys, _) => "Off-beat chords",
        (Sound::Pluck, 0) => "Arpeggio",
        (Sound::Pluck, _) => "Falling arpeggio",
        (_, 0) => "Call and answer",
        _ => "Sparse motif",
    };
    Suggestion::notes(title, at, notes)
}

struct Frame {
    index: usize,
    /// Position in the new part, which alternates calls and answers.
    turn: usize,
    end: f32,
    unit: f32,
}

fn bass(s: &Setting, bar: &Frame, c: Chord, next: Option<Chord>, variant: usize) -> Vec<Note> {
    let root = i32::from(c.root) + if c.root < 4 { 36 } else { 24 };
    let mut hits: Vec<f32> = s.kick.get(bar.index).cloned().unwrap_or_default();
    if hits.len() < 2 || variant > 0 {
        hits = [0., 1.5, 2., 3.5].map(|b| b * bar.unit).into();
    }
    hits.sort_by(f32::total_cmp);
    hits.dedup_by(|a, b| *a - *b < 0.2);
    if hits.first().is_none_or(|h| *h > 0.1) {
        hits.insert(0, 0.);
    }
    hits.retain(|h| *h < bar.end - 0.1);
    let mut out = vec![];
    for (i, &start) in hits.iter().enumerate() {
        let until = hits.get(i + 1).copied().unwrap_or(bar.end);
        let mut pitch = root;
        if i > 0 && i + 1 == hits.len() {
            // Lean into the next root on the last hit of the bar.
            pitch = match next.filter(|n| n.root != c.root).zip(s.scale) {
                Some((n, scale)) => {
                    let goal = place(n.root, root);
                    scale.step(goal, if goal > root { -1 } else { 1 })
                }
                None => root + i32::from(c.fifth),
            };
        } else if i > 0 && (start / bar.unit).fract() > 0.1 {
            pitch = root + 12;
        }
        out.push(Note::new(
            fold(pitch),
            start,
            ((until - start) * 0.85).clamp(0.2, bar.unit * 1.5),
            if i == 0 { 0.84 } else { 0.7 },
        ));
    }
    out
}

/// Four voices near middle C, each moving to the closest tone of the new chord.
fn voices(c: Chord, register: &mut Option<Vec<i32>>) -> Vec<u8> {
    let tones: Vec<u8> = c.tones().collect();
    let next: Vec<i32> = match register {
        None => {
            let mut low = place(c.root, 58);
            let mut v = vec![low];
            for t in &tones[1..] {
                low += (i32::from(*t) - low).rem_euclid(12);
                v.push(low);
            }
            v
        }
        Some(old) => {
            let center = old.iter().sum::<i32>() / old.len() as i32;
            // Choose the inversion whose centre moves least.
            (0..tones.len())
                .map(|k| {
                    let mut p = place(tones[k], center - 5);
                    let mut v = vec![p];
                    for j in 1..tones.len() {
                        p += (i32::from(tones[(k + j) % tones.len()]) - p).rem_euclid(12);
                        v.push(p);
                    }
                    v
                })
                .min_by_key(|v| {
                    (v.iter().sum::<i32>() / v.len() as i32 - 62).abs()
                        + v.iter()
                            .zip(old.iter())
                            .map(|(a, b)| (a - b).abs())
                            .sum::<i32>()
                })
                .unwrap_or_default()
        }
    };
    *register = Some(next.clone());
    next.into_iter().map(fold).collect()
}

fn pad(bar: &Frame, c: Chord, register: &mut Option<Vec<i32>>) -> Vec<Note> {
    voices(c, register)
        .into_iter()
        .map(|p| Note::new(p, 0., bar.end * 0.98, 0.5))
        .collect()
}

fn keys(
    s: &Setting,
    bar: &Frame,
    c: Chord,
    register: &mut Option<Vec<i32>>,
    variant: usize,
) -> Vec<Note> {
    let v = voices(c, register);
    let u = bar.unit;
    // Answer the bass instead of doubling every attack.
    let busy = |b: f32| {
        s.bass
            .get(bar.index)
            .is_some_and(|x| x.iter().any(|h| (h - b).abs() < TIGHT))
    };
    let hits: Vec<(f32, f32)> = if variant > 0 {
        let mut hits = vec![];
        let mut b = u * 0.5;
        while b < bar.end {
            hits.push((b, u * 0.4));
            b += u;
        }
        hits
    } else {
        let push = if busy(u * 1.5) { 2.5 } else { 1.5 };
        vec![(0., u * push * 0.9), (u * push, (bar.end - u * push) * 0.9)]
    };
    hits.into_iter()
        .filter(|(b, _)| *b < bar.end)
        .enumerate()
        .flat_map(|(i, (b, d))| {
            let level = if i == 0 { 0.66 } else { 0.54 };
            v.iter()
                .map(move |&p| Note::new(p, b, d.max(0.1), level))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn pluck(bar: &Frame, c: Chord, variant: usize) -> Vec<Note> {
    let mut ladder: Vec<i32> = vec![];
    let mut p = place(c.root, 60);
    for t in c.tones().chain([c.root, (c.root + c.third) % 12]) {
        p += (i32::from(t) - p).rem_euclid(12);
        if ladder.last() == Some(&p) {
            p += 12;
        }
        ladder.push(p);
    }
    let step = bar.unit / 2.;
    let order: &[usize] = if variant == 0 {
        &[0, 2, 1, 3, 4, 3, 1, 2]
    } else {
        &[4, 3, 2, 1, 3, 2, 1, 0]
    };
    let count = (bar.end / step).round() as usize;
    (0..count)
        // Breathe at the end of every second bar.
        .filter(|i| bar.turn.is_multiple_of(2) || i + 2 < count)
        .map(|i| {
            let k = order[i % order.len()].min(ladder.len() - 1);
            Note::new(
                fold(ladder[k]),
                i as f32 * step,
                step * 0.9,
                if i % 4 == 0 { 0.7 } else { 0.52 },
            )
        })
        .collect()
}

fn motif(s: &Setting, bar: &Frame, c: Chord, variant: usize) -> Vec<Note> {
    let u = bar.unit;
    let base = c.nearest(74);
    let step = |by: i32| s.scale.map_or(base + by * 2, |x| x.step(base, by));
    let line: Vec<(f32, f32, i32)> = match (variant, bar.turn % 4) {
        (0, 0) => vec![
            (0.5, 0.5, step(0)),
            (1., 0.5, step(1)),
            (1.5, 1.4, c.nearest(step(2))),
        ],
        (0, 1) => vec![(1.5, 0.5, step(1)), (2., 1.5, step(0))],
        (0, 2) => vec![
            (0.5, 0.5, step(0)),
            (1., 0.5, step(1)),
            (1.5, 0.5, c.nearest(step(3))),
            (2.5, 1.2, step(2)),
        ],
        (0, _) => vec![(0., 0.5, step(1)), (0.5, 2.4, step(0))],
        (_, k) if k % 2 == 0 => vec![(0., 2., step(0)), (2.5, 1., c.nearest(step(-2)))],
        _ => vec![(1., 2.5, step(0))],
    };
    line.into_iter()
        .map(|(b, d, p)| Note::new(fold(p), b * u, d * u * 0.95, 0.62))
        .collect()
}

fn kit(at: &Place, targets: &[Bar], s: &Setting) -> Vec<Suggestion> {
    let playing = targets.iter().any(|t| s.drums.get(t.index) == Some(&true));
    let context = s.chords.iter().any(Option::is_some) || !at.clip().notes.is_empty() || playing;
    if !context {
        return vec![];
    }
    let shapes: &[(&str, u8)] = if playing {
        // Another kit carries the beat. Add colour around it.
        &[("Percussion layer", 0), ("Off-beat hats", 1)]
    } else {
        &[
            ("Beat from the bass", 2),
            ("Straight beat", 3),
            ("Half-time", 4),
        ]
    };
    shapes
        .iter()
        .filter_map(|&(title, shape)| {
            let mut notes = vec![];
            for t in targets {
                let start = at.p.meter.bar_start(t.index as u32 + 1);
                let u = at.p.meter.signature_at(start).unit();
                let offset = start - at.clip().start;
                let end = t.end - offset;
                let mut hit = |pitch: u8, b: f32, v: f32| {
                    if b < end - 1e-3 && b + offset >= t.from - 1e-3 {
                        notes.push(Note::new(pitch, b + offset, 0.2, v));
                    }
                };
                let beats = (end / u).round() as usize;
                match shape {
                    0 => {
                        for i in 0..beats * 4 {
                            if i % 4 == 2 || i % 16 == 7 || i % 16 == 13 {
                                hit(37, i as f32 * u / 4., if i % 4 == 2 { 0.4 } else { 0.55 });
                            }
                        }
                        for b in (1..beats).step_by(2) {
                            hit(39, b as f32 * u, 0.45);
                        }
                    }
                    1 => {
                        for b in 0..beats {
                            hit(46, (b as f32 + 0.5) * u, 0.42);
                        }
                    }
                    _ => {
                        let bass = s.bass.get(t.index).filter(|b| b.len() > 1 && shape == 2);
                        if let Some(bass) = bass {
                            for &b in bass.iter().filter(|b| {
                                // Leave the backbeat to the snare.
                                let beat = **b / u;
                                (beat.round() - beat).abs() > 0.1 || beat.round() as i32 % 2 == 0
                            }) {
                                hit(
                                    36,
                                    (b / u * 4.).round() * u / 4.,
                                    if b < 0.1 { 0.92 } else { 0.8 },
                                );
                            }
                        } else {
                            hit(36, 0., 0.92);
                            if shape != 4 && beats > 3 {
                                hit(36, u * 2., 0.84);
                            }
                            if shape == 4 && beats > 3 {
                                hit(36, u * 3.5, 0.66);
                            }
                        }
                        if shape == 4 {
                            hit(38, (beats / 2) as f32 * u, 0.82);
                        } else if beats == 3 {
                            hit(38, u * 2., 0.72);
                        } else {
                            for b in (1..beats).step_by(2) {
                                hit(38, b as f32 * u, 0.8);
                            }
                        }
                        for i in 0..beats * 2 {
                            hit(42, i as f32 * u / 2., if i % 2 == 0 { 0.5 } else { 0.32 });
                        }
                    }
                }
            }
            Suggestion::notes(title, at, notes)
        })
        .collect()
}
