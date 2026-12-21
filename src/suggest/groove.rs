//! Continue a drum pattern lane by lane, with fills where a phrase turns over.
use super::*;

const KICK: u8 = 36;
const SNARE: u8 = 38;
const CLAP: u8 = 39;
const CRASH: u8 = 49;
const HATS: [u8; 3] = [42, 44, 46];

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Fill,
    Plain,
    Build,
    Half,
}

pub(super) fn ideas(at: &Place, edited: Option<u8>) -> Vec<Suggestion> {
    let Some(last) = at.bars.last() else {
        return vec![];
    };
    let mut bars = by_bar(at.p, at.source(), last.index + 1);
    let first = at.bars[0].index;
    for list in &mut bars[first + 1..] {
        list.clear();
    }
    if bars.iter().map(Vec::len).sum::<usize>() < 2 {
        return part::ideas(at, &at.bars);
    }
    let turns = at.bars.iter().any(|b| at.closes_phrase(b.index)) && at.bars.len() > 1;
    let mut out = vec![];
    if turns {
        out.extend(develop(at, &bars, edited, Shape::Fill));
    }
    out.extend(develop(at, &bars, edited, Shape::Plain));
    if at.bars.len() > 1 {
        out.extend(develop(at, &bars, edited, Shape::Build));
        out.extend(develop(at, &bars, edited, Shape::Half));
    }
    out
}

fn develop(
    at: &Place,
    history: &[Vec<Note>],
    edited: Option<u8>,
    shape: Shape,
) -> Option<Suggestion> {
    let meter = &at.p.meter;
    let mut bars = history.to_vec();
    let mut out = vec![];
    let mut changed = false;
    for (i, target) in at.bars.iter().enumerate() {
        let start = meter.bar_start(target.index as u32 + 1);
        let sig = meter.signature_at(start);
        let offset = start - at.clip().start;
        let end = target.end - offset;
        let cursor = at.cursor - offset;
        let here = std::mem::take(&mut bars[target.index]);
        let source = period(&bars, target.index, true)
            .filter(|k| meter.signature_at(meter.bar_start((target.index - k) as u32 + 1)) == sig)
            .map(|k| typical(&bars, target.index, k));
        let mut made = match source {
            Some(b) => bars[b].clone(),
            None if i == 0 => pulse(&here, edited, end, sig.unit()),
            None => return None,
        };
        if i == 0 {
            // Keep what is written. A lane already heading somewhere belongs to
            // the player, and an edited lane only continues past the edit.
            let busy = here
                .iter()
                .any(|n| Some(n.pitch) != edited && n.start > cursor);
            made.retain(|n| {
                let lane = here.iter().filter(|h| h.pitch == n.pitch);
                let ahead = lane.clone().any(|h| h.start > cursor + TIGHT);
                let started = lane.count() > 0;
                match edited {
                    Some(pitch) if pitch == n.pitch => n.start > cursor + TIGHT && !ahead,
                    Some(_) => !started && !busy,
                    None => n.start >= cursor - 1e-3 && !ahead,
                }
            });
        } else {
            let turn = at.closes_phrase(target.index);
            let unit = sig.unit();
            match shape {
                Shape::Fill if turn && end >= unit * 2. => {
                    changed |= fill(&mut made, &bars, target.index, end, unit)
                }
                Shape::Build => changed |= build(&mut made, i, at.bars.len(), end),
                Shape::Half => changed |= half(&mut made, end, unit),
                _ => {}
            }
            // Land on the new phrase when this kit has a crash to land with.
            if shape == Shape::Fill
                && at.closes_phrase(target.index - 1)
                && history.iter().flatten().any(|n| n.pitch == CRASH)
                && !made.iter().any(|n| n.pitch == CRASH && n.start < TIGHT)
            {
                made.push(Note::new(CRASH, 0., 0.25, 0.8));
            }
        }
        made.retain(|n| n.start < end - MIN_NOTE_BEATS);
        for n in &made {
            let mut n = *n;
            n.start += offset;
            out.push(n);
        }
        let list = &mut bars[target.index];
        *list = here;
        list.extend(made);
        list.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
        // A fill or build is a one-off. The groove after it comes from before.
        if shape != Shape::Plain && i > 0 && at.closes_phrase(target.index) {
            let k = source.unwrap_or(target.index);
            if k < target.index {
                bars[target.index] = bars[k].clone();
            }
        }
    }
    if matches!(shape, Shape::Fill | Shape::Build | Shape::Half) && !changed {
        return None;
    }
    let title = match shape {
        Shape::Fill => "Groove + fill",
        Shape::Plain => "Groove",
        Shape::Build => "Build",
        Shape::Half => "Half-time",
    };
    Suggestion::notes(title, at, out)
}

/// The bar one period back, unless that was a one-off and the bars around it agree.
fn typical(bars: &[Vec<Note>], at: usize, back: usize) -> usize {
    let source = at - back;
    if back >= 4 {
        return source;
    }
    let first = at.saturating_sub(4);
    let score = |b: usize| {
        (first..at)
            .filter(|&k| k != b && !bars[k].is_empty())
            .map(|k| alike(&bars[b], &bars[k], true))
            .sum::<f32>()
    };
    (first..at)
        .rev()
        .filter(|b| !bars[*b].is_empty() && (at - b).is_multiple_of(back))
        .fold(
            source,
            |a, b| if score(b) > score(a) + 0.35 { b } else { a },
        )
}

/// Finish the first bar from the spacing the player has set up so far.
fn pulse(here: &[Note], edited: Option<u8>, end: f32, unit: f32) -> Vec<Note> {
    let mut out = here.to_vec();
    let mut lanes: Vec<u8> = here.iter().map(|n| n.pitch).collect();
    lanes.sort_unstable();
    lanes.dedup();
    for lane in lanes {
        let hits: Vec<_> = here.iter().filter(|n| n.pitch == lane).collect();
        let last = *hits[hits.len() - 1];
        let step = if hits.len() > 1 {
            last.start - hits[hits.len() - 2].start
        } else if matches!(lane, SNARE | CLAP) {
            // A backbeat answers two beats later.
            unit * 2.
        } else if edited == Some(lane) && lane == KICK {
            unit * 2.
        } else {
            continue;
        };
        if step < 0.12 {
            continue;
        }
        let mut k = 1;
        while last.start + step * (k as f32) < end - 1e-3 {
            let mut n = hits[(hits.len() + k) % 2 % hits.len()].to_owned();
            n.start = last.start + step * k as f32;
            out.push(n);
            k += 1;
        }
    }
    out
}

/// Reuse a turnaround already played in this song, or roll into the next phrase.
pub(super) fn fill(
    made: &mut Vec<Note>,
    bars: &[Vec<Note>],
    at: usize,
    end: f32,
    unit: f32,
) -> bool {
    let own = (3..at).rev().find(|&b| {
        (at - b).is_multiple_of(4)
            && bars[b].len() > 2
            && !bars[b - 1].is_empty()
            && alike(&bars[b], &bars[b - 1], true) < 0.9
    });
    if let Some(b) = own {
        let changed = alike(made, &bars[b], true) < 0.999;
        *made = bars[b].clone();
        // The period already copied that fill, so it is still a fill.
        return changed || !made.is_empty();
    }
    let used = |pitch: u8| bars.iter().flatten().any(|n| n.pitch == pitch);
    let lane = [SNARE, CLAP, 45, 37].into_iter().find(|&k| used(k));
    let Some(lane) = lane.or_else(|| made.last().map(|n| n.pitch)) else {
        return false;
    };
    let from = end - unit;
    made.retain(|n| n.start < from - 1e-3 || n.pitch == KICK && n.start < from + 1e-3);
    let step = unit / 4.;
    let tom = used(45) && lane != 45;
    for (k, velocity) in [0.52, 0.62, 0.76, 0.92].into_iter().enumerate() {
        let pitch = if tom && k >= 2 { 45 } else { lane };
        made.push(Note::new(
            pitch,
            from + step * k as f32,
            step * 0.9,
            velocity,
        ));
    }
    // One quiet pickup leads into it.
    let early = from - step * 1.;
    if !made
        .iter()
        .any(|n| (n.start - early).abs() < TIGHT && n.pitch == lane)
    {
        made.push(Note::new(lane, early, step * 0.9, 0.34));
    }
    true
}

/// Tighten the hats over the first bars, then add snares toward the end.
fn build(made: &mut Vec<Note>, i: usize, count: usize, end: f32) -> bool {
    let hats: Vec<_> = made
        .iter()
        .filter(|n| HATS.contains(&n.pitch))
        .copied()
        .collect();
    let mut changed = false;
    for pair in hats.windows(2) {
        let gap = pair[1].start - pair[0].start;
        if gap >= 0.45 {
            let mut n = pair[0];
            n.pitch = HATS[0];
            n.start += gap / 2.;
            n.duration = n.duration.min(gap / 2.);
            n.velocity *= 0.7;
            made.push(n);
            changed = true;
        }
    }
    let progress = i as f32 / (count - 1).max(1) as f32;
    if progress > 0.6 {
        let step = if i + 1 == count { 0.25 } else { 0.5 };
        let from = if i + 1 == count { end / 2. } else { 0. };
        let mut at = from;
        while at < end - 1e-3 {
            if !made
                .iter()
                .any(|n| n.pitch == SNARE && (n.start - at).abs() < TIGHT)
            {
                let level = 0.35 + 0.5 * ((at - from) / (end - from));
                made.push(Note::new(SNARE, at, step * 0.9, level));
            }
            at += step;
        }
        changed = true;
    }
    changed
}

/// Move the backbeat to the middle of the bar and thin the kick.
fn half(made: &mut Vec<Note>, end: f32, unit: f32) -> bool {
    let Some(snare) = made
        .iter()
        .find(|n| matches!(n.pitch, SNARE | CLAP) && n.velocity > 0.4)
        .copied()
    else {
        return false;
    };
    let mid = (end / unit / 2.).round() * unit;
    made.retain(|n| {
        !matches!(n.pitch, SNARE | CLAP)
            && (n.pitch != KICK || n.start < unit || (n.start >= mid + unit * 0.4))
    });
    made.push(Note {
        start: mid,
        ..snare
    });
    true
}
