//! Deterministic MIDI transformations and tap tempo estimation.

use crate::editor::Snap;
use crate::model::{Clip, MIN_NOTE_BEATS, MeterMap, Note};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Direction {
    Up,
    Down,
    UpDown,
}

#[derive(Clone, Copy)]
pub(crate) enum Edit {
    Quantize {
        grid: f32,
        percent: u8,
    },
    Humanize {
        beats: f32,
        velocity: f32,
        seed: u32,
    },
    Strum {
        spacing: f32,
    },
    Arpeggiate {
        direction: Direction,
        rate: f32,
    },
    Chop(u8),
    Glue,
    Reverse,
    Invert,
    Snap([bool; 12]),
}

pub(crate) fn scale(key: &str) -> Option<[bool; 12]> {
    let key = key
        .trim()
        .to_lowercase()
        .replace('♭', "b")
        .replace('♯', "#");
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
    let steps = match mode.trim() {
        "" | "major" | "maj" => [0, 2, 4, 5, 7, 9, 11],
        "minor" | "min" | "m" => [0, 2, 3, 5, 7, 8, 10],
        _ => return None,
    };
    let mut mask = [false; 12];
    for step in steps {
        mask[(root + step) % 12] = true;
    }
    Some(mask)
}

fn jitter(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed >> 8) as f32 / 8388608. - 1.
}

/// Pure clip-local edit. Empty selection is a no-op. Structural edits reorder
/// selected notes, so callers should clear their index after replacement.
pub(crate) fn apply(
    clip: &Clip,
    indices: &[usize],
    meter: &MeterMap,
    edit: Edit,
) -> Result<Vec<Note>, &'static str> {
    let mut selected = vec![false; clip.notes.len()];
    for &i in indices {
        *selected.get_mut(i).ok_or("Note selection changed")? = true;
    }
    let (mut notes, mut out): (Vec<_>, Vec<_>) = clip
        .notes
        .iter()
        .copied()
        .enumerate()
        .partition(|(i, _)| selected[*i]);
    if notes.is_empty() {
        return Ok(clip.notes.to_vec());
    }
    let last = clip.length.next_down();
    let mut generated = Vec::new();
    let mut emit = |note: Note| {
        if generated.len() + out.len() >= 100_000 {
            return Err("Too many notes");
        }
        if note.start < clip.length {
            generated.push(note);
        }
        Ok(())
    };
    match edit {
        Edit::Quantize { grid, percent } if grid.is_finite() && grid > 0. => {
            for (_, n) in &mut notes {
                let target =
                    Snap::from(grid).snap(meter, clip.start, clip.start + n.start) - clip.start;
                if target < clip.length {
                    n.start = (n.start + (target - n.start) * f32::from(percent.min(100)) / 100.)
                        .clamp(0., last);
                }
            }
        }
        Edit::Humanize {
            beats,
            velocity,
            mut seed,
        } if beats.is_finite() && velocity.is_finite() => {
            for (_, n) in &mut notes {
                n.start = (n.start + beats * jitter(&mut seed)).clamp(0., last);
                n.velocity = (n.velocity + velocity * jitter(&mut seed)).clamp(0., 1.);
            }
        }
        Edit::Reverse => {
            let left = notes.iter().map(|(_, n)| n.start).fold(last, f32::min);
            let right = notes
                .iter()
                .map(|(_, n)| n.start + n.duration)
                .fold(0., f32::max);
            for (_, n) in &mut notes {
                n.start = (left + (right - (n.start + n.duration))).clamp(0., last);
            }
        }
        Edit::Invert => {
            let low = notes.iter().map(|(_, n)| n.pitch).min().unwrap();
            let high = notes.iter().map(|(_, n)| n.pitch).max().unwrap();
            for (_, n) in &mut notes {
                n.pitch = low + (high - n.pitch);
            }
        }
        Edit::Snap(mask) => {
            for (_, n) in &mut notes {
                n.pitch = (0..128u8)
                    .filter(|p| mask[*p as usize % 12])
                    .min_by_key(|p| p.abs_diff(n.pitch))
                    .unwrap_or(n.pitch);
            }
        }
        Edit::Glue => {
            notes.sort_by(|a, b| {
                a.1.pitch
                    .cmp(&b.1.pitch)
                    .then(a.1.start.total_cmp(&b.1.start))
            });
            let mut prev = notes[0].1;
            for &(_, n) in &notes[1..] {
                if prev.pitch == n.pitch && (prev.start + prev.duration - n.start).abs() < 0.0001 {
                    prev.duration += n.duration;
                } else {
                    emit(prev)?;
                    prev = n;
                }
            }
            emit(prev)?;
            notes.clear();
        }
        Edit::Chop(parts) if parts > 0 => {
            for (_, n) in notes.drain(..) {
                let duration = n.duration / f32::from(parts);
                if duration < MIN_NOTE_BEATS {
                    return Err("Steps too short");
                }
                for i in 0..parts {
                    emit(Note {
                        start: n.start + duration * f32::from(i),
                        duration,
                        ..n
                    })?;
                }
            }
        }
        Edit::Strum { spacing } if spacing.is_finite() => {
            sort_chords(&mut notes);
            for chord in notes.chunk_by_mut(|a, b| a.1.start == b.1.start) {
                let count = chord.len();
                for (i, (_, n)) in chord.iter_mut().enumerate() {
                    let step = if spacing < 0. { count - 1 - i } else { i };
                    n.start = (n.start + spacing.abs() * step as f32).min(last);
                }
            }
        }
        Edit::Arpeggiate { direction, rate } if rate.is_finite() && rate >= MIN_NOTE_BEATS => {
            sort_chords(&mut notes);
            for chord in notes.chunk_by(|a, b| a.1.start == b.1.start) {
                let start = chord[0].1.start;
                let span = chord
                    .iter()
                    .map(|(_, n)| n.duration)
                    .fold(0., f32::max)
                    .min(clip.length - start);
                let len = chord.len();
                if span < MIN_NOTE_BEATS {
                    return Err("Too little space before clip end");
                }
                for i in 0..(span / rate).ceil() as usize {
                    let offset = i as f32 * rate;
                    let duration = rate.min(span - offset);
                    if duration < MIN_NOTE_BEATS {
                        break;
                    }
                    let k = match direction {
                        Direction::Up => i % len,
                        Direction::Down => len - 1 - i % len,
                        Direction::UpDown if len > 1 => {
                            let peak = len - 1;
                            peak - peak.abs_diff(i % (2 * peak))
                        }
                        Direction::UpDown => 0,
                    };
                    emit(Note {
                        start: start + offset,
                        duration,
                        ..chord[k].1
                    })?;
                }
            }
            notes.clear();
        }
        _ => return Err("Invalid tool settings"),
    }
    out.extend(notes);
    out.sort_by_key(|(i, _)| *i);
    Ok(out.into_iter().map(|(_, n)| n).chain(generated).collect())
}

fn sort_chords(notes: &mut [(usize, Note)]) {
    notes.sort_by(|a, b| {
        a.1.start
            .total_cmp(&b.1.start)
            .then(a.1.pitch.cmp(&b.1.pitch))
    });
}

#[derive(Clone, Default)]
pub(crate) struct Taps(Vec<f64>);
impl Taps {
    pub(crate) fn tap(&mut self, now: f64) -> Option<f32> {
        if let Some(&last) = self.0.last() {
            if now - last > 2. {
                self.0.clear();
            } else if now - last < 0.19999 {
                return None;
            }
        }
        self.0.push(now);
        if self.0.len() > 5 {
            self.0.remove(0);
        }
        (self.0.len() > 1)
            .then(|| (60. * (self.0.len() - 1) as f32 / (now - self.0[0]) as f32).clamp(30., 300.))
    }
}

#[cfg(test)]
mod tests;
