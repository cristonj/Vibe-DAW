//! Written notes from a recording.
//!
//! Four spectra are read at thirds of a semitone every hundredth of a second.
//! Long windows tell neighbouring keys apart and short ones tell moments. A
//! small fixed network then weighs every key at every step with a second of
//! context on both sides, looking at the key's own overtones and at the keys it
//! could be mistaken for. It answers three things: does a note start here, is
//! the key sounding, and exactly when within the step.
//! `docs/development.md` says how its numbers in `transcribe.bin` were found.
use super::*;
use crate::parallel;

mod ear;
mod net;
use ear::{CLUES, Desk, Ear, KEYS, LOW, Look};
use net::{Memory, Net};

/// One sounding note in seconds of the recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub start: f32,
    pub end: f32,
    pub pitch: u8,
    /// 0 to 1 against the loudest note.
    pub level: f32,
}

/// Steps in a second.
const PACE: f32 = 100.;
/// How sure a start has to be. Higher leaves out more doubtful notes.
const BAR: f32 = 1.5;
/// Starts this far under the bar can no longer move a note.
const HINT: f32 = 6.;
/// How sure a key has to be to keep sounding.
const HOLD: f32 = 0.;
/// Quieter recordings hold nothing to write down.
const SILENT: f32 = 1e-4;
/// Two starts of a key within this many steps are one.
const TWICE: usize = 5;
/// Seconds of silence heard before the recording.
const LEAD: f32 = 0.25;
/// Tasks take this many steps or looks each.
const BATCH: usize = 64;

/// Notes in order of their attacks. Empty when nothing has a clear pitch,
/// None when cancelled.
pub fn transcribe(frames: &[Frame], rate: u32, cancel: Cancel) -> Option<Vec<Heard>> {
    listen(frames, rate, cancel, Net::get(), BAR)
}

/// A stricter onset threshold keeps repeated strums without accepting as
/// many spurious notes. The general listener remains better for some voices.
pub fn guitar(frames: &[Frame], rate: u32, cancel: Cancel) -> Option<Vec<Heard>> {
    listen(frames, rate, cancel, Net::guitar(), 2.0)
}

fn listen(frames: &[Frame], rate: u32, cancel: Cancel, net: &Net, bar: f32) -> Option<Vec<Heard>> {
    if rate == 0 || frames.is_empty() {
        return Some(vec![]);
    }
    // Without a silence before it, the first note would seem to have begun earlier.
    let lead = (LEAD * rate as f32) as usize;
    let mut sound = vec![0f32; lead];
    sound.extend(frames.iter().map(|f| (f[0] + f[1]) * 0.5));
    let top = sound.iter().fold(0f32, |a, v| a.max(v.abs()));
    if !top.is_finite() || top < SILENT {
        return Some(vec![]);
    }
    let gain = 1. / top;
    sound.iter_mut().for_each(|v| *v *= gain);
    let ear = Ear::new(rate);
    let belief = believe(&ear, &sound, cancel, net, bar)?;
    let mut notes = belief.notes(bar);
    let levels = steps(notes.len(), cancel, |range| {
        let mut desk = ear.desk();
        range
            .map(|i| ear.level(&sound, notes[i].start, notes[i].pitch, &mut desk))
            .collect()
    })?;
    let top = levels.iter().fold(1e-9f32, |a, v| a.max(*v));
    for (note, level) in notes.iter_mut().zip(levels) {
        note.level = (level / top).sqrt();
        note.start = (note.start - LEAD).max(0.);
        note.end = (note.end - LEAD).max(note.start + 0.03);
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    Some(notes)
}

/// Where a note may start.
#[derive(Clone, Copy)]
struct Start {
    step: usize,
    key: usize,
    sure: f32,
    /// Steps from the middle of this one to the attack.
    shift: f32,
}
#[derive(Default)]
struct Belief {
    /// In order of steps.
    starts: Vec<Start>,
    /// One bit for each sounding key at each step.
    sounding: Vec<u128>,
}
/// A stretch of the recording that one thread goes through step by step.
struct Reader<'a> {
    memory: Memory<'a>,
    desk: Desk,
    looks: Box<[Look; 2]>,
    /// The next step to look at, and the steps to answer for.
    at: usize,
    span: std::ops::Range<usize>,
    found: Belief,
}

/// Listens to every step. Each stretch starts early enough to know all that
/// matters to its first answer, so the split never changes a note.
fn believe(ear: &Ear, sound: &[f32], cancel: Cancel, net: &Net, bar: f32) -> Option<Belief> {
    let count = ear.steps(sound.len());
    let loud = ear.loud(sound, cancel)?;
    let reach = net.reach();
    let part = count
        .div_ceil(parallel::width())
        .max(reach * 2)
        .next_multiple_of(2);
    let mut readers: Vec<_> = (0..count)
        .step_by(part)
        .map(|from| {
            // Looks come in pairs, so every stretch pairs the same steps.
            let at = from.saturating_sub(reach) & !1;
            Reader {
                memory: Memory::new(net, at, count),
                desk: ear.desk(),
                looks: Box::new([[[0.; ear::ROWS]; 4]; 2]),
                at,
                span: from..(from + part).min(count),
                found: Belief::default(),
            }
        })
        .collect();
    // Return to the caller between rounds, so a closed window stops promptly.
    while readers.iter().any(|r| r.at < r.span.end + reach) {
        if cancel() {
            return None;
        }
        parallel::map(readers.iter_mut().collect(), |r: &mut Reader| {
            let to = (r.at + BATCH).min(r.span.end + reach);
            let mut clues = vec![0.; KEYS * CLUES];
            let mut told = [[0.; 3]; KEYS];
            for step in r.at..to {
                if step < count {
                    if step % 2 == 0 {
                        ear.look(sound, [step, step + 1], &mut r.desk, &mut r.looks);
                    }
                    ear::clues(&r.looks[step % 2], loud, &mut clues);
                    r.memory.step(Some(&clues), &mut told);
                } else {
                    r.memory.step(None, &mut told);
                }
                if step >= r.span.start + reach {
                    r.found.add(step - reach, &told, bar);
                }
            }
            r.at = to;
        });
    }
    let mut all = Belief::default();
    for r in readers {
        all.starts.extend(r.found.starts);
        all.sounding.extend(r.found.sounding);
    }
    Some(all)
}
impl Belief {
    fn add(&mut self, step: usize, told: &[[f32; 3]; KEYS], bar: f32) {
        let mut on = 0;
        for (key, &[sure, sounding, shift]) in told.iter().enumerate() {
            on |= u128::from(sounding > HOLD) << key;
            if sure > bar - HINT {
                self.starts.push(Start {
                    step,
                    key,
                    sure,
                    shift,
                });
            }
        }
        self.sounding.push(on);
    }
    /// One note for every rise of belief in a start.
    fn notes(&self, bar: f32) -> Vec<Heard> {
        let mut keys = vec![vec![]; KEYS];
        for s in &self.starts {
            keys[s.key].push(*s);
        }
        let mut out = vec![];
        for (key, starts) in keys.iter().enumerate() {
            let mut kept: Vec<(Start, f32)> = vec![];
            for (i, s) in starts.iter().enumerate().filter(|(_, s)| s.sure > bar) {
                let near = &starts[i.saturating_sub(2)..(i + 3).min(starts.len())];
                let beaten = near
                    .iter()
                    .any(|n| match n.step as isize - s.step as isize {
                        -2 | -1 => n.sure > s.sure,
                        1 | 2 => n.sure >= s.sure,
                        _ => false,
                    });
                if beaten {
                    continue;
                }
                let (mut sum, mut weight) = (0f32, 0f32);
                for n in near.iter().filter(|n| n.step.abs_diff(s.step) < 2) {
                    let w = 1. / (1. + (-n.sure).exp());
                    sum += w * (n.step as f32 - s.step as f32 + n.shift);
                    weight += w;
                }
                let start: f32 = ((s.step as f32 + sum / weight) / PACE).max(0.);
                match kept.last_mut() {
                    Some((last, at)) if s.step - last.step < TWICE => {
                        if s.sure > last.sure {
                            *at = start;
                            *last = *s;
                        } else {
                            last.step = s.step;
                        }
                    }
                    _ => kept.push((*s, start)),
                }
            }
            for (i, (s, start)) in kept.iter().enumerate() {
                let next = kept.get(i + 1).map_or(self.sounding.len(), |n| n.0.step);
                // A gap of a few steps is a wobble, a longer one is a release.
                let mut end = s.step + 2;
                let held = self.sounding.iter().enumerate().take(next).skip(end);
                for (step, on) in held {
                    if on >> key & 1 == 1 {
                        end = step + 1;
                    } else if step - end >= 3 {
                        break;
                    }
                }
                out.push(Heard {
                    start: *start,
                    end: (end.min(next) as f32 / PACE).max(start + 0.03),
                    pitch: (LOW + key) as u8,
                    level: 0.,
                });
            }
        }
        out
    }
}

/// Runs `work` over batches of steps on every spare core, in order.
pub(super) fn steps<R: Send>(
    count: usize,
    cancel: Cancel,
    work: impl Fn(std::ops::Range<usize>) -> Vec<R> + Sync,
) -> Option<Vec<R>> {
    let mut out = Vec::with_capacity(count);
    // Return to the caller between groups, so a closed window stops promptly.
    for group in (0..count).step_by(BATCH * 64) {
        if cancel() {
            return None;
        }
        let end = (group + BATCH * 64).min(count);
        let batches = (group..end)
            .step_by(BATCH)
            .map(|a| a..(a + BATCH).min(end))
            .collect();
        out.extend(parallel::map(batches, &work).into_iter().flatten());
    }
    Some(out)
}

pub(super) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / n as f32).cos())
        .collect()
}
/// A logarithm within 0.0001, quick enough for every bin of every spectrum.
pub(super) fn quick_ln(v: f32) -> f32 {
    let bits = v.to_bits();
    let whole = ((bits >> 23) as i32 - 127) as f32;
    let x = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000) - 1.;
    // Least squares over one octave, exact at both ends.
    let part =
        x * (1.441_74 + x * (-0.707_77 + x * (0.412_344 + x * (-0.190_319 + x * 0.044_005))));
    (whole + part) * std::f32::consts::LN_2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, Project, Sound as Voice, Track};

    /// (pitch, start, duration) in beats at 120 BPM.
    type Tune = Vec<(u8, f32, f32)>;

    fn play(voice: Voice, tune: &Tune) -> Vec<Frame> {
        let mut p = Project {
            bpm: 120.,
            ..Default::default()
        };
        let mut t = Track::new("Take", voice);
        let end = tune.iter().fold(0f32, |a, n| a.max(n.1 + n.2)) + 2.;
        let mut c = Clip::new("Take", 0., end);
        for &(pitch, start, length) in tune {
            c.add(pitch, start, length, 0.8);
        }
        t.clips = vec![c].into();
        p.tracks = vec![t];
        crate::audio::render_range(&p, 0., end, None, false, &|| false).unwrap()
    }
    fn score(x: &[Frame], rate: u32, tune: &Tune) -> (f32, Vec<Heard>) {
        let heard = transcribe(x, rate, &|| false).unwrap();
        let mut free: Vec<_> = heard.iter().collect();
        let right = tune
            .iter()
            .filter(|n| {
                free.iter()
                    .position(|h| h.pitch == n.0 && (h.start - n.1 * 0.5).abs() < 0.06)
                    .map(|i| free.remove(i))
                    .is_some()
            })
            .count();
        let f = 2. * right as f32 / (heard.len() + tune.len()).max(1) as f32;
        (f, heard)
    }
    fn melody(low: u8) -> Tune {
        let steps = [0u8, 4, 7, 12, 11, 7, 5, 4, 2, 2, 5, 9, 7, 4, 0, 0];
        steps
            .iter()
            .enumerate()
            .map(|(i, s)| (low + s, i as f32 * 0.5, 0.45))
            .collect()
    }
    fn chords(low: u8) -> Tune {
        [
            [0u8, 4, 7],
            [5, 9, 12],
            [7, 11, 14],
            [0, 4, 7],
            [9, 12, 16],
            [2, 5, 9],
        ]
        .iter()
        .enumerate()
        .flat_map(|(i, c)| c.map(|n| (low + n, i as f32 * 2., 1.8)))
        .collect()
    }
    /// Harmonics with vibrato, breath noise and soft attacks, like a singer.
    fn sung(rate: u32, tune: &Tune, cents: f32) -> Vec<Frame> {
        let end = tune.iter().fold(0f32, |a, n| a.max(n.1 + n.2)) * 0.5 + 0.5;
        let mut x = vec![[0f32; 2]; (end * rate as f32) as usize];
        let mut seed = 7u32;
        for f in &mut x {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *f = [(seed as f32 / u32::MAX as f32 - 0.5) * 0.004; 2];
        }
        for &(pitch, start, length) in tune {
            let mut phase = 0f32;
            let n = (length * 0.5 * rate as f32) as usize;
            for i in 0..n {
                let t = i as f32 / rate as f32;
                let wobble = (TAU * 5.5 * t).sin() * 0.35 * (t * 4.).min(1.);
                let scoop = -0.8 * (-t * 40.).exp();
                let note = pitch as f32 + cents / 100. + wobble + scoop;
                phase += TAU * 440. * 2f32.powf((note - 69.) / 12.) / rate as f32;
                let edge = (t * 40.).min((n - i) as f32 / rate as f32 * 30.).min(1.);
                let v = (1..9)
                    .map(|h| (phase * h as f32).sin() / (h as f32).powf(1.3))
                    .sum::<f32>();
                let f = &mut x[(start * 0.5 * rate as f32) as usize + i];
                f[0] += v * edge * 0.2;
                f[1] += v * edge * 0.2;
            }
        }
        x
    }

    #[test]
    fn hears_a_singer_and_a_chord_but_no_noise() {
        // Enough to catch a broken stage, the ignored test below measures more.
        let tune = melody(55);
        let (f, heard) = score(&sung(44_100, &tune, 30.), 44_100, &tune);
        assert!(f > 0.8, "singer {f}: {heard:?}");
        assert!(heard.windows(2).all(|n| n[0].start <= n[1].start));
        assert!(heard.iter().all(|n| n.end > n.start && n.level <= 1.));

        let tune = chords(48);
        let (f, heard) = score(&play(Voice::SYNTHS[0], &tune), 48_000, &tune);
        assert!(f > 0.7, "chords {f}: {heard:?}");

        let guitar_notes = guitar(&play(Voice::SYNTHS[0], &tune), 48_000, &|| false).unwrap();
        assert!(!guitar_notes.is_empty());
        assert!(
            guitar_notes
                .iter()
                .all(|n| n.end > n.start && n.level.is_finite())
        );

        let mut seed = 7u32;
        let noise: Vec<Frame> = (0..96_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [seed as f32 / u32::MAX as f32 - 0.5; 2]
            })
            .collect();
        for quiet in [&[][..], &[[0.; 2]; 10], &[[0.; 2]; 48_000], &noise] {
            assert_eq!(transcribe(quiet, 48_000, &|| false), Some(vec![]));
            assert_eq!(guitar(quiet, 48_000, &|| false), Some(vec![]));
        }
        assert_eq!(transcribe(&noise, 48_000, &|| true), None);
    }

    #[test]
    #[ignore = "prints accuracy by instrument, run separately in release mode"]
    fn hears_every_instrument() {
        for voice in Voice::SYNTHS {
            for (name, tune) in [
                ("melody 36", melody(36)),
                ("melody 48", melody(48)),
                ("melody 60", melody(60)),
                ("melody 72", melody(72)),
                ("chords 48", chords(48)),
                ("chords 60", chords(60)),
            ] {
                let (f, heard) = score(&play(voice, &tune), 48000, &tune);
                println!(
                    "{} {name}: {f:.2} · {} of {}",
                    voice.name(),
                    heard.len(),
                    tune.len()
                );
            }
        }
        for rate in [22_050, 44_100, 48_000, 96_000] {
            for cents in [0., -35., 30.] {
                let tune = melody(55);
                let (f, heard) = score(&sung(rate, &tune, cents), rate, &tune);
                println!(
                    "sung {rate} {cents}: {f:.2} · {} of {}",
                    heard.len(),
                    tune.len()
                );
            }
        }
    }
}
