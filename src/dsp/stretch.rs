//! Independent time, pitch and formant changes with warp markers.
use super::*;
use crate::{
    files::Sample,
    model::{Clip, Clock, StretchMode},
};
use std::sync::Arc;

pub(crate) use super::cache::Plan;

/// A clip's recording after its `Treatment`, ready to play at normal speed.
/// The clip's varispeed `semitones`, gain, fades and repeat still apply on top.
#[derive(Clone)]
pub struct Prepared {
    pub sample: Arc<Sample>,
    /// Seconds into `sample` that sound at the clip start.
    pub offset: f64,
    /// `reverse` has already been applied to `sample`.
    pub reversed: bool,
    /// The loop region in `sample` seconds, with crossfade.
    pub looped: Option<(f64, f64, f64)>,
}

/// Untreated clips return at once. Treated audio comes from a bounded cache
/// shared by playback, export and the editor. Blocks while rendering.
pub fn prepared(sample: &Arc<Sample>, clip: &Clip, clock: &Clock) -> Prepared {
    match Plan::new(sample, clip, clock) {
        Some(plan) => plan.with(plan.wait()),
        None => untreated(sample, clip),
    }
}
/// Like `prepared`, but starts a background render and returns None until it
/// is done. The interface uses this to draw waveforms.
pub fn ready(sample: &Arc<Sample>, clip: &Clip, clock: &Clock) -> Option<Prepared> {
    match Plan::new(sample, clip, clock) {
        Some(plan) => Some(plan.with(plan.poll()?)),
        None => Some(untreated(sample, clip)),
    }
}
pub(super) fn untreated(sample: &Arc<Sample>, clip: &Clip) -> Prepared {
    Prepared {
        sample: sample.clone(),
        offset: clip.offset as f64,
        reversed: false,
        looped: clip
            .loop_region
            .map(|l| (l.start as f64, l.end as f64, l.crossfade as f64)),
    }
}

/// When each moment of a recording sounds inside its clip, without rendering.
pub(crate) struct Place {
    map: Vec<(f64, f64)>,
    /// Semitones added by the clip's speed and pitch.
    pub pitch: f32,
    speed: f64,
    /// The recording's length when it plays backwards.
    reversed: Option<f64>,
    /// (clip second, from, to) for each time the audio is played through.
    passes: Vec<(f64, f64, f64)>,
    end: f64,
}
impl Place {
    /// `end` is the clip's length in seconds.
    pub fn new(sample: &Arc<Sample>, c: &Clip, clock: &Clock, end: f64) -> Self {
        let length = sample.frames.len() as f64 / sample.rate as f64;
        let plan = Plan::new(sample, c, clock);
        let pitch = c.semitones + if plan.is_some() { c.time.pitch } else { 0. };
        let (map, offset, looped, count) = match plan {
            Some(plan) => plan.timing(),
            None => {
                let raw = untreated(sample, c);
                (vec![], raw.offset, raw.looped, length)
            }
        };
        let speed = 2f64.powf(c.semitones as f64 / 12.);
        let mut passes = vec![];
        if !c.repeat {
            passes.push((0., offset, count));
        } else if count > 0. {
            let (lo, hi) = looped
                .map(|(a, b, x)| (a, b.min(count), x))
                .filter(|(a, b, _)| b > a)
                .map_or((0., count), |(a, b, x)| (a + x.min((b - a) * 0.5), b));
            let mut from = if offset >= hi {
                lo + (offset - hi) % (hi - lo)
            } else {
                offset
            };
            let mut at = 0.;
            // A loop shorter than a note is a texture, not a rhythm to write.
            while at < end && passes.len() < 4096 && (hi - lo) / speed > 0.05 {
                passes.push((at, from, hi));
                at += (hi - from) / speed;
                from = lo;
            }
        }
        Self {
            map,
            pitch,
            speed,
            reversed: c.reverse.then_some(length),
            passes,
            end,
        }
    }
    /// Clip seconds at which the recording's `a` to `b` is heard.
    pub fn times(&self, a: f64, b: f64) -> impl Iterator<Item = (f64, f64)> + '_ {
        let (a, b) = self.reversed.map_or((a, b), |n| (n - b, n - a));
        let (a, b) = (interp(&self.map, a), interp(&self.map, b));
        self.passes.iter().filter_map(move |&(at, from, to)| {
            let start = at + (a.max(from) - from) / self.speed;
            let end = (at + (b.min(to) - from) / self.speed).min(self.end);
            (end - start > 0.04).then_some((start, end))
        })
    }
}

/// Render `source` through a monotonic time map of (output second, source
/// second) pairs, extrapolated beyond both ends, producing `length` seconds.
/// `pitch` and `formant` are in semitones.
#[allow(clippy::too_many_arguments)]
pub fn render(
    source: &[Frame],
    rate: u32,
    map: &[(f64, f64)],
    length: f64,
    pitch: f32,
    formant: Option<f32>,
    mode: StretchMode,
    cancel: Cancel,
) -> Option<Vec<Frame>> {
    let ratio = 2f64.powf(pitch as f64 / 12.);
    let len = (length * rate as f64).round() as usize;
    if cancel() || rate == 0 || len > 64 * 1024 * 1024 {
        return None;
    }
    if pitch == 0.
        && formant.unwrap_or_default() == 0.
        && map.iter().all(|(a, b)| a == b)
        && len == source.len()
    {
        return Some(source.to_vec());
    }
    process(source, rate, map, len, &[ratio], formant, mode, cancel)
}
pub(super) fn interp(m: &[(f64, f64)], t: f64) -> f64 {
    if m.len() < 2 {
        return t;
    }
    let j = m.partition_point(|p| p.0 < t).clamp(1, m.len() - 1);
    let (a, b) = m[j - 1];
    let (c, d) = m[j];
    b + (t - a) * (d - b) / (c - a)
}
/// One analysis window, moved to its output phase and back to audio.
struct Grain {
    center: usize,
    /// Output seconds before pitch shifting.
    time: f64,
    ratio: f64,
    /// The source frame under the window's center.
    pos: isize,
    bins: [Vec<C>; 2],
    mag: Vec<f32>,
    energy: f32,
    /// The louder channel of each bin, and its turn since the last window.
    loud: Vec<C>,
    turn: Vec<f32>,
    phase: Vec<f32>,
}
impl Grain {
    fn new(n: usize) -> Self {
        let count = n / 2 + 1;
        Self {
            center: 0,
            time: 0.,
            ratio: 1.,
            pos: 0,
            bins: [vec![C::default(); n], vec![C::default(); n]],
            mag: vec![0.; count],
            energy: 0.,
            loud: vec![C::default(); count],
            turn: vec![0.; count],
            phase: vec![0.; count],
        }
    }
    fn analyse(&mut self, b: &Bank, x: &[Frame], scratch: &mut [C]) {
        b.read_into(x, self.pos, &mut self.bins, scratch);
        let [left, right] = &self.bins;
        for (k, (mag, loud)) in self.mag.iter_mut().zip(&mut self.loud).enumerate() {
            let (l, r) = (left[k].norm_sqr(), right[k].norm_sqr());
            *mag = (l + r).sqrt();
            *loud = if l >= r { left[k] } else { right[k] };
        }
        self.energy = self.mag.iter().sum::<f32>();
    }
    fn follow(&mut self, last: &[C]) {
        for ((turn, v), last) in self.turn.iter_mut().zip(&self.loud).zip(last) {
            *turn = (v * last.conj()).arg();
        }
    }
    fn synthesize(&mut self, b: &Bank, width: usize, formant: Option<f64>, scratch: &mut [C]) {
        let count = self.mag.len();
        let mut sums = Vec::new();
        if formant.is_some() {
            sums.reserve_exact(count + 1);
            sums.push(0.);
            let mut sum = 0.;
            sums.extend(self.mag.iter().map(|m| {
                sum += m;
                sum
            }));
        }
        let env = |k: usize| {
            let a = k.saturating_sub(width);
            let e = (k + width + 1).min(count);
            (sums[e] - sums[a]) / (e - a) as f32 + 1e-7
        };
        let mut rotation = C::default();
        let mut last = None;
        for (k, &phase) in self.phase.iter().enumerate() {
            let gain = formant.map_or(1., |f| {
                let dest = (k as f64 * self.ratio / f).round() as usize;
                (env(dest.min(count - 1)) / env(k)).clamp(0.08, 12.)
            });
            if last != Some(phase.to_bits()) {
                rotation = C::from_polar(1., phase);
                last = Some(phase.to_bits());
            }
            let a = rotation * gain;
            for channel in &mut self.bins {
                channel[k] *= a
            }
        }
        b.invert(&mut self.bins, scratch);
    }
}
/// Windows handled together. Enough to keep every core busy, few enough to
/// stop within milliseconds.
const GRAINS: usize = 192;

#[allow(clippy::too_many_arguments)]
pub(super) fn process(
    x: &[Frame],
    rate: u32,
    map: &[(f64, f64)],
    len: usize,
    ratios: &[f64],
    formant: Option<f32>,
    mode: StretchMode,
    cancel: Cancel,
) -> Option<Vec<Frame>> {
    let mut out = vocode(x, rate, map, len, ratios, formant, mode, cancel)?;
    level(x, &mut out);
    Some(out)
}
fn level(x: &[Frame], out: &mut [Frame]) {
    let power = |s: &[Frame]| {
        s.iter().flatten().map(|&v| (v * v) as f64).sum::<f64>() / s.len().max(1) as f64
    };
    let gain = (power(x) / power(out).max(1e-20)).sqrt().min(10.) as f32;
    for v in out.iter_mut().flatten() {
        *v *= gain
    }
}
/// Only the output frames in `range`, without waiting for the rest. Phases
/// start fresh, so this stands in for the full render rather than joining it.
#[allow(clippy::too_many_arguments)]
pub(super) fn excerpt(
    source: &[Frame],
    reverse: bool,
    rate: u32,
    map: &[(f64, f64)],
    range: std::ops::Range<usize>,
    pitch: f32,
    formant: Option<f32>,
    mode: StretchMode,
) -> Option<Vec<Frame>> {
    let r = rate as f64;
    // Windows overlap, so the first few need a lead-in before they are whole.
    let lead = range.start.min(rate as usize / 8);
    let from = (range.start - lead) as f64 / r;
    let at = |t: f64| (interp(map, t) * r).round() as isize;
    let pad = rate as isize / 6;
    let clamp = |v: isize| v.clamp(0, source.len() as isize) as usize;
    let (first, last) = (at(from), at(range.end as f64 / r));
    let (lo, hi) = (clamp(first - pad), clamp(last + pad));
    if hi <= lo {
        return Some(vec![[0.; 2]; range.len()]);
    }
    let reversed;
    let x = if reverse {
        let n = source.len();
        reversed = source[n - hi..n - lo]
            .iter()
            .rev()
            .copied()
            .collect::<Vec<_>>();
        &reversed[..]
    } else {
        &source[lo..hi]
    };
    let map: Vec<_> = map
        .iter()
        .map(|&(t, s)| (t - from, s - lo as f64 / r))
        .collect();
    let ratio = 2f64.powf(pitch as f64 / 12.);
    let len = range.len() + lead;
    let mut out = vocode(x, rate, &map, len, &[ratio], formant, mode, &|| false)?;
    level(&x[clamp(first) - lo..clamp(last) - lo], &mut out);
    out.drain(..lead);
    Some(out)
}
#[allow(clippy::too_many_arguments)]
fn vocode(
    x: &[Frame],
    rate: u32,
    map: &[(f64, f64)],
    len: usize,
    ratios: &[f64],
    formant: Option<f32>,
    mode: StretchMode,
    cancel: Cancel,
) -> Option<Vec<Frame>> {
    let r = rate as f64;
    let drums = mode == StretchMode::Drums;
    let b = Bank::new(
        rate,
        match mode {
            StretchMode::Music => 40,
            StretchMode::Voice => 21,
            _ => 10,
        },
    );
    let n = b.n;
    let h = n / 4;
    let count = n / 2 + 1;
    let mut curve = vec![(0., 0.)];
    for (i, &p) in ratios.iter().enumerate() {
        let end = if i + 1 == ratios.len() {
            len as f64
        } else {
            (i + 1) as f64 * r / 100.
        };
        let &(a, t) = curve.last()?;
        curve.push((a + (end - t) * p, end));
    }
    let size = curve.last()?.0.ceil() as usize;
    if size > 96 * 1024 * 1024 {
        return None;
    }
    let mut y = vec![[0.; 2]; size];
    let mut prev = vec![C::default(); count];
    let mut rot = vec![0f32; count];
    let mut last = 0isize;
    let mut old_energy = 0.;
    let mut anchor = None;
    let inverse: Vec<_> = map.iter().map(|&(a, b)| (b, a)).collect();
    let envelope_ratio = formant.map(|f| 2f64.powf(f as f64 / 12.));
    let width = (180. * n as f64 / r) as usize + 2;
    let centers: Vec<_> = b.centers(size).collect();
    let mut grains: Vec<_> = (0..centers.len().min(GRAINS))
        .map(|_| Grain::new(n))
        .collect();
    let mut peaks = Vec::new();
    // Transforms are independent, so they share the cores. Only the running
    // phase has to be followed in order.
    const RUN: usize = 12;
    for centers in centers.chunks(GRAINS) {
        if cancel() {
            return None;
        }
        let grains = &mut grains[..centers.len()];
        for (g, &i) in grains.iter_mut().zip(centers) {
            g.center = i;
            g.time = interp(&curve, i as f64);
            g.ratio = ratios[((g.time * 100. / r) as usize).min(ratios.len() - 1)];
            g.pos = (interp(map, g.time / r) * r).round() as isize;
        }
        crate::parallel::map(grains.chunks_mut(RUN).collect(), |run: &mut [Grain]| {
            let mut scratch = b.scratch();
            for i in 0..run.len() {
                let (before, rest) = run.split_at_mut(i);
                rest[0].analyse(&b, x, &mut scratch);
                if let Some(before) = before.last() {
                    rest[0].follow(&before.loud)
                }
            }
        });
        for i in (0..grains.len()).step_by(RUN) {
            let (before, rest) = grains.split_at_mut(i);
            rest[0].follow(before.last().map_or(&prev, |g| &g.loud));
        }
        prev.copy_from_slice(&grains[grains.len() - 1].loud);
        for g in grains.iter_mut() {
            let (i, t, pos, energy) = (g.center, g.time, g.pos, g.energy);
            let mag = &g.mag;
            let delta = (pos - last) as f32;
            if energy > old_energy * if drums { 1.35 } else { 1.85 } && energy > 1e-6 {
                // Pin the strongest leading edge to its mapped output time.
                let lo = (pos - n as isize / 2).max(0) as usize;
                let hi = ((pos + n as isize / 2).max(0) as usize).min(x.len());
                if let Some(slice) = x.get(lo..hi) {
                    let mx = slice.iter().copied().map(peak).fold(0., f32::max);
                    if let Some(j) = slice.iter().position(|&f| peak(f) > mx * 0.65) {
                        let at = (lo + j) as f64;
                        let target = interp(&inverse, at / r) * r;
                        anchor = Some((at, (i as f64 + (target - t) * g.ratio).round()));
                    }
                }
            }
            old_energy = energy;
            let lock = anchor.filter(|(a, _)| (*a - pos as f64).abs() < n as f64 * 0.5);
            peaks.clear();
            for k in 0..count {
                let omega = TAU * k as f32 / n as f32;
                if let Some((a, out)) = lock {
                    rot[k] = omega * ((a - pos as f64) - (out - i as f64)) as f32
                } else if delta > 0. {
                    let error = g.turn[k] - omega * delta;
                    rot[k] += (omega + (error - TAU * (error / TAU).round()) / delta)
                        * (h as f32 - delta);
                    rot[k] %= TAU;
                }
                if (k == 0 || mag[k] > mag[k - 1]) && (k + 1 == count || mag[k] >= mag[k + 1]) {
                    peaks.push(k)
                }
            }
            if peaks.is_empty() {
                peaks.push(0)
            }
            last = pos;
            if lock.is_none() {
                // A peak and its neighbours share the same phase correction.
                let mut j = 0;
                for (k, phase) in g.phase.iter_mut().take(count).enumerate() {
                    while j + 1 < peaks.len() && 2 * k > peaks[j] + peaks[j + 1] {
                        j += 1
                    }
                    *phase = rot[peaks[j]];
                }
                rot.copy_from_slice(&g.phase);
            } else {
                g.phase.copy_from_slice(&rot);
            }
        }
        crate::parallel::map(grains.chunks_mut(RUN).collect(), |run: &mut [Grain]| {
            let mut scratch = b.scratch();
            for g in run {
                g.synthesize(&b, width, envelope_ratio, &mut scratch)
            }
        });
        for g in grains.iter() {
            b.overlap(&mut y, g.center, &g.bins)
        }
    }
    if ratios == [1.] {
        return Some(y);
    }
    if ratios.len() == 1 {
        return resample(&y, len, ratios[0], cancel);
    }
    // Keep only the starting phase of each chunk. Preserve the original
    // order of additions so tuning remains identical across chunk seams.
    const CHUNK: usize = 16384;
    let ratio_at = |i: usize| ratios[((i as f64 * 100. / r) as usize).min(ratios.len() - 1)];
    let mut from = 0f64;
    let mut out = vec![[0.; 2]; len];
    for (block, part) in out.chunks_mut(CHUNK * 16).enumerate() {
        if cancel() {
            return None;
        }
        let parts = part
            .chunks_mut(CHUNK)
            .enumerate()
            .map(|(j, frames)| {
                let start = (block * 16 + j) * CHUNK;
                let at = from;
                for i in start..start + frames.len() {
                    from += ratio_at(i);
                }
                (frames, start, at)
            })
            .collect();
        crate::parallel::map(
            parts,
            |(out, start, mut pos): (&mut [Frame], usize, f64)| {
                for (i, f) in out.iter_mut().enumerate() {
                    let p = ratio_at(start + i);
                    let cut = 1. / p.max(1.) as f32;
                    let mut total = 0.;
                    for j in -15..=16 {
                        let d = j as f32 - pos.fract() as f32;
                        let a = PI * d * cut;
                        let w = if a.abs() < 1e-6 { 1. } else { a.sin() / a }
                            * (0.5 + 0.5 * (PI * d / 16.).cos());
                        if let Some(v) = y.get((pos as isize + j) as usize) {
                            for c in 0..2 {
                                f[c] += v[c] * w
                            }
                        }
                        total += w;
                    }
                    for v in f {
                        *v /= total
                    }
                    pos += p;
                }
            },
        );
    }
    Some(out)
}

// Constant pitch can share a polyphase sinc table across independent chunks.
fn resample(input: &[Frame], len: usize, ratio: f64, cancel: Cancel) -> Option<Vec<Frame>> {
    let cutoff = 1. / ratio.max(1.) as f32;
    let table: Vec<[f32; 32]> = (0..=1024)
        .map(|p| {
            let mut taps = std::array::from_fn(|j| {
                let d = j as f32 - 15. - p as f32 / 1024.;
                let a = PI * d * cutoff;
                let sinc = if a.abs() < 1e-6 { 1. } else { a.sin() / a };
                sinc * (0.5 + 0.5 * (PI * d / 16.).cos())
            });
            let sum = taps.iter().sum::<f32>();
            for v in &mut taps {
                *v /= sum
            }
            taps
        })
        .collect();
    let mut out = vec![[0.; 2]; len];
    let table = &table;
    for (block, part) in out.chunks_mut(262144).enumerate() {
        if cancel() {
            return None;
        }
        let chunks = part.chunks_mut(65536).enumerate().collect();
        crate::parallel::map(chunks, |(chunk, slice): (usize, &mut [Frame])| {
            for (i, f) in slice.iter_mut().enumerate() {
                let pos = (block * 262144 + chunk * 65536 + i) as f64 * ratio;
                let weights = &table[(pos.fract() * 1024.).round() as usize];
                for (j, w) in weights.iter().enumerate() {
                    if let Some(v) = input.get((pos as usize + j).wrapping_sub(15)) {
                        f[0] += v[0] * w;
                        f[1] += v[1] * w
                    }
                }
            }
        });
    }
    Some(out)
}
