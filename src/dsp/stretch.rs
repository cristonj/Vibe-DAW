//! Independent time, pitch and formant changes with warp markers.
use super::*;
use crate::{
    files::Sample,
    model::{Clip, Clock, StretchMode},
};
use std::sync::Arc;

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
    cache::get(sample, clip, clock, true).unwrap_or_else(|| untreated(sample, clip))
}
/// Like `prepared`, but starts a background render and returns None until it
/// is done. The interface uses this to draw waveforms.
pub fn ready(sample: &Arc<Sample>, clip: &Clip, clock: &Clock) -> Option<Prepared> {
    cache::get(sample, clip, clock, false)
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
    for i in b.centers(size) {
        if cancel() {
            return None;
        }
        let t = interp(&curve, i as f64);
        let ratio = ratios[((t * 100. / r) as usize).min(ratios.len() - 1)];
        let pos = (interp(map, t / r) * r).round() as isize;
        let mut z = b.read(x, pos);
        let mag: Vec<_> = (0..count)
            .map(|k| (z[0][k].norm_sqr() + z[1][k].norm_sqr()).sqrt())
            .collect();
        let energy = mag.iter().sum::<f32>();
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
                    anchor = Some((at, (i as f64 + (target - t) * ratio).round()));
                }
            }
        }
        old_energy = energy;
        let lock = anchor.filter(|(a, _)| (*a - pos as f64).abs() < n as f64 * 0.5);
        let mut peaks = Vec::new();
        for k in 0..count {
            let c = if z[0][k].norm_sqr() >= z[1][k].norm_sqr() {
                0
            } else {
                1
            };
            let v = z[c][k];
            let omega = TAU * k as f32 / n as f32;
            if let Some((a, out)) = lock {
                rot[k] = omega * ((a - pos as f64) - (out - i as f64)) as f32
            } else if delta > 0. {
                let error = (v * prev[k].conj()).arg() - omega * delta;
                rot[k] +=
                    (omega + (error - TAU * (error / TAU).round()) / delta) * (h as f32 - delta);
                rot[k] %= TAU;
            }
            prev[k] = v;
            if (k == 0 || mag[k] > mag[k - 1]) && (k + 1 == count || mag[k] >= mag[k + 1]) {
                peaks.push(k)
            }
        }
        last = pos;
        let mut sums = vec![0.];
        if formant.is_some() {
            for &m in &mag {
                sums.push(sums.last()? + m)
            }
        }
        let width = (180. * n as f64 / r) as usize + 2;
        let env = |k: usize| {
            let a = k.saturating_sub(width);
            let e = (k + width + 1).min(count);
            (sums[e] - sums[a]) / (e - a) as f32 + 1e-7
        };
        // A peak and its neighbours share the same phase correction.
        let mut j = 0;
        let mut rotation = C::default();
        let mut previous_peak = usize::MAX;
        for k in 0..count {
            while j + 1 < peaks.len() && 2 * k > peaks[j] + peaks[j + 1] {
                j += 1
            }
            let phase = if lock.is_some() {
                rot[k]
            } else {
                rot[peaks[j]]
            };
            let gain = envelope_ratio.map_or(1., |f| {
                let dest = (k as f64 * ratio / f).round() as usize;
                (env(dest.min(count - 1)) / env(k)).clamp(0.08, 12.)
            });
            if lock.is_some() || previous_peak != j {
                rotation = C::from_polar(1., phase);
                previous_peak = j;
            }
            rot[k] = phase;
            let a = rotation * gain;
            for channel in &mut z {
                channel[k] *= a
            }
        }
        b.add(&mut y, i, z);
    }
    let mut out = if ratios == [1.] {
        y
    } else if ratios.len() == 1 {
        resample(&y, len, ratios[0], cancel)?
    } else {
        let mut out = vec![[0.; 2]; len];
        let mut pos = 0f64;
        for (i, f) in out.iter_mut().enumerate() {
            if i % 4096 == 0 && cancel() {
                return None;
            }
            let p = ratios[((i as f64 * 100. / r) as usize).min(ratios.len() - 1)];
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
        out
    };
    let power = |s: &[Frame]| {
        s.iter().flatten().map(|&v| (v * v) as f64).sum::<f64>() / s.len().max(1) as f64
    };
    let gain = (power(x) / power(&out).max(1e-20)).sqrt().min(10.) as f32;
    for v in out.iter_mut().flatten() {
        *v *= gain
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
        std::thread::scope(|scope| {
            for (chunk, slice) in part.chunks_mut(65536).enumerate() {
                scope.spawn(move || {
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
        });
    }
    Some(out)
}
