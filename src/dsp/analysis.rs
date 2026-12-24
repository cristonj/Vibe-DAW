//! Measurements the Producer and the editor rely on.
use super::*;
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Levels {
    pub seconds: f32,
    /// Null when silent.
    pub peak_dbfs: Option<f32>,
    pub true_peak_dbfs: Option<f32>,
    pub rms_dbfs: Option<f32>,
    /// Integrated loudness, ITU-R BS.1770 gating.
    pub lufs: Option<f32>,
    pub crest_db: Option<f32>,
    /// Samples at or above full scale.
    pub clipped: usize,
    /// -1 to 1. Low or negative values collapse in mono.
    pub correlation: Option<f32>,
    /// Side energy relative to mid in dB.
    pub width_db: Option<f32>,
    pub dc_offset: f32,
}
/// Feedforward and feedback coefficients, then two samples of state per channel.
type Biquad = ([f32; 3], [f32; 2], [[f32; 2]; 2]);
/// The two filters of ITU-R BS.1770, for both channels.
pub(super) struct Weighting([Biquad; 2]);
impl Weighting {
    pub fn new(rate: u32) -> Self {
        let r = rate.max(1) as f32;
        Self([true, false].map(|shelf| {
            let k = (PI * (if shelf { 1681.974 } else { 38.135 }) / r).tan();
            let q = if shelf { 0.707175 } else { 0.500327 };
            let den = 1. + k / q + k * k;
            let a = [2. * (k * k - 1.) / den, (1. - k / q + k * k) / den];
            let b = if shelf {
                let g = 1.584864;
                let m = 1.25872 * k / q;
                [
                    (g + m + k * k) / den,
                    2. * (k * k - g) / den,
                    (g - m + k * k) / den,
                ]
            } else {
                [1., -2., 1.]
            };
            (b, a, [[0.; 2]; 2])
        }))
    }
    pub fn run(&mut self, mut f: Frame) -> Frame {
        for (b, a, z) in &mut self.0 {
            for (x, [u, v]) in f.iter_mut().zip(z) {
                let y = b[0] * *x + *u;
                *u = b[1] * *x - a[0] * y + *v;
                *v = b[2] * *x - a[1] * y;
                *x = y;
            }
        }
        f
    }
}
/// Loudness units of a mean square after weighting.
pub(super) fn units(energy: f32) -> f32 {
    -0.691 + 10. * energy.log10()
}
/// Integrated loudness from the mean square of each tenth of a second.
pub(super) fn gated(blocks: &[f32]) -> Option<f32> {
    let energies: Vec<_> = blocks
        .windows(4.min(blocks.len().max(1)))
        .map(|w| w.iter().sum::<f32>() / w.len() as f32)
        .collect();
    let mut gate = 10f32.powf((-70. + 0.691) / 10.);
    let mut loudness = None;
    for _ in 0..2 {
        let mut count = 0;
        let sum = energies
            .iter()
            .filter(|&&e| e >= gate)
            .inspect(|_| count += 1)
            .sum::<f32>();
        if count > 0 {
            let e = sum / count as f32;
            loudness = Some(units(e));
            gate = gate.max(e * 0.1)
        }
    }
    loudness
}
/// The highest value between samples too, where it exceeds `most`. Interpolating
/// needs 11 frames before a point and 12 after it.
pub(super) fn true_peak(padded: &[Frame], most: f32) -> f32 {
    static TAPS: std::sync::OnceLock<[[f32; 24]; 3]> = std::sync::OnceLock::new();
    let taps = TAPS.get_or_init(|| {
        std::array::from_fn(|p| {
            std::array::from_fn(|i| {
                let a = PI * (i as f32 - 11. - (p + 1) as f32 * 0.25);
                a.sin() / a * (0.5 + 0.5 * (a / 12.).cos())
            })
        })
    });
    // A point between samples can only exceed the loudest one if its neighborhood
    // is loud enough, so quiet blocks never need the interpolation.
    let gain = taps
        .iter()
        .map(|t| t.iter().map(|w| w.abs()).sum::<f32>())
        .fold(1., f32::max);
    let mut tp = padded.iter().copied().map(peak).fold(most, f32::max);
    for start in (0..padded.len().saturating_sub(23)).step_by(64) {
        let block = &padded[start..(start + 64 + 23).min(padded.len())];
        if block.iter().copied().map(peak).fold(0., f32::max) * gain <= tp {
            continue;
        }
        for near in block.windows(24) {
            for filter in taps {
                let mut v = [0f32; 2];
                for (s, w) in near.iter().zip(filter) {
                    v[0] += s[0] * w;
                    v[1] += s[1] * w
                }
                tp = tp.max(peak(v))
            }
        }
    }
    tp
}
pub fn levels(frames: &[Frame], rate: u32) -> Levels {
    let r = rate.max(1) as f32;
    let mut info = Levels {
        seconds: frames.len() as f32 / r,
        ..Default::default()
    };
    if frames.is_empty() {
        return info;
    }
    let mut weighting = Weighting::new(rate);
    let x: Vec<_> = frames.iter().map(|&f| weighting.run(f)).collect();
    let hop = (rate as usize / 10).max(1);
    let blocks: Vec<_> = x
        .chunks(hop)
        .map(|s| s.iter().flatten().map(|v| v * v).sum::<f32>() / s.len() as f32)
        .collect();
    info.lufs = gated(&blocks);
    let mut max = 0f32;
    let (mut l, mut rr, mut cross, mut dc) = (0f64, 0f64, 0f64, 0f64);
    for &f in frames {
        let [a, b] = f.map(f64::from);
        l += a * a;
        rr += b * b;
        cross += a * b;
        dc += a + b;
        max = max.max(peak(f));
        info.clipped += f.iter().filter(|v| v.abs() >= 1.).count();
    }
    let mut padded = vec![[0f32; 2]; 11];
    padded.extend_from_slice(frames);
    padded.extend([[0.; 2]; 12]);
    let tp = true_peak(&padded, max);
    let len = 2. * frames.len() as f64;
    info.dc_offset = (dc / len) as f32;
    if max > 0. {
        let rms = db(((l + rr) / len).sqrt() as f32);
        info.peak_dbfs = Some(db(max));
        info.true_peak_dbfs = Some(db(tp));
        info.rms_dbfs = Some(rms);
        info.crest_db = Some(db(max) - rms);
        if l * rr > 0. {
            info.correlation = Some((cross / (l * rr).sqrt()).clamp(-1., 1.) as f32)
        }
        let mid = l + rr + 2. * cross;
        if mid > 0. {
            info.width_db = Some(db(((l + rr - 2. * cross).max(0.) / mid).sqrt() as f32))
        }
    }
    info
}

/// Mean level in dBFS of ten octave bands centred on 31.5 Hz to 16 kHz.
pub const BANDS: [f32; 10] = [
    31.5, 63., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
pub fn spectrum(frames: &[Frame], rate: u32) -> [f32; 10] {
    let b = Bank::new(rate, 90);
    let mut power = [0.; 10];
    for i in (0..frames.len()).step_by(b.n / 2) {
        let z = b.read(frames, i as isize);
        for k in 1..=b.n / 2 {
            let hz = k as f32 * rate as f32 / b.n as f32;
            let idx = (hz / 31.5).log2().round() as isize;
            if let Some(p) = power.get_mut(idx as usize) {
                *p += z[0][k].norm_sqr() + z[1][k].norm_sqr()
            }
        }
    }
    power.map(|p| db((p / (0.75 * b.n as f32 * frames.len().max(1) as f32)).sqrt()))
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Transient {
    pub second: f32,
    /// 0 to 1 relative to the strongest attack.
    pub strength: f32,
}
/// Attacks in time order. `sensitivity` 0 keeps only the strongest, 1 the most.
pub fn transients(frames: &[Frame], rate: u32, sensitivity: f32) -> Vec<Transient> {
    let b = Bank::new(rate, 12);
    let hop = (rate as usize / 400).max(1);
    let mut prev = vec![0.; b.n / 2];
    let mut flux = Vec::new();
    for i in (0..frames.len() + b.n / 2).step_by(hop) {
        let z = b.read(frames, i as isize);
        let mut sum = 0.;
        for (k, m) in prev.iter_mut().enumerate() {
            let a = (z[0][k].norm_sqr() + z[1][k].norm_sqr()).sqrt();
            sum += (a - *m).max(0.);
            *m = a
        }
        flux.push(sum)
    }
    let max = flux.iter().copied().fold(0., f32::max);
    let mut out = Vec::new();
    for (j, &f) in flux.iter().enumerate() {
        if f <= 0.
            || f < max * (1. - 0.97 * sensitivity)
            || flux[j.saturating_sub(6)..(j + 7).min(flux.len())]
                .iter()
                .any(|v| *v > f)
        {
            continue;
        }
        let i = j * hop;
        let lo = i.saturating_sub(hop);
        let hi = (i + b.n / 2).min(frames.len());
        if lo >= hi {
            continue;
        }
        let mx = frames[lo..hi].iter().copied().map(peak).fold(0., f32::max);
        if let Some(k) = frames[lo..hi].iter().position(|&v| peak(v) >= mx * 0.4) {
            let second = (lo + k) as f32 / rate as f32;
            if out
                .last()
                .is_none_or(|p: &Transient| second - p.second > 0.018)
            {
                out.push(Transient {
                    second,
                    strength: f / max,
                })
            }
        }
    }
    out
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Tempo {
    pub bpm: f32,
    /// 0 to 1. Below 0.3 the pulse is unclear.
    pub confidence: f32,
    /// Detected beats in seconds.
    pub beats: Vec<f32>,
}
/// `hint` favours the octave nearest a known tempo.
pub fn tempo(frames: &[Frame], rate: u32, hint: Option<f32>) -> Option<Tempo> {
    let attacks = transients(frames, rate, 0.85);
    if attacks.len() < 3 {
        return None;
    }
    let mut signal = vec![0f32; frames.len() * 200 / rate as usize + 5];
    for a in &attacks {
        let i = (a.second * 200.).round() as usize;
        for j in 0..5 {
            signal[i + j] += a.strength * (3. - (j as f32 - 2.).abs())
        }
    }
    let energy = signal.iter().map(|v| v * v).sum::<f32>();
    let (mut score, mut lag) = (0., 0);
    for d in 50..=240.min(signal.len() / 2) {
        let corr = signal
            .iter()
            .zip(&signal[d..])
            .map(|(a, b)| a * b)
            .sum::<f32>()
            / energy;
        let s = corr * (1. - 0.12 * (12000. / d as f32 / hint.unwrap_or(120.)).log2().abs());
        if s > score {
            score = s;
            lag = d
        }
    }
    if lag == 0 {
        return None;
    }
    let mut period = lag as f32 / 200.;
    if let Some(h) = hint.filter(|&h| h > 0. && h.is_finite()) {
        period *= 2f32.powf((60. / h / period).log2().round().clamp(-2., 2.))
    }
    let seconds = frames.len() as f32 / rate as f32;
    let (period, phase) = fit(&attacks, period, seconds);
    Some(Tempo {
        bpm: 60. / period,
        confidence: score.clamp(0., 1.),
        beats: follow(&attacks, period, phase, seconds),
    })
}

/// How close an attack is to a beat: 1 on it, near 0 beyond about 40 ms.
fn near(distance: f32) -> f32 {
    (-(distance / 0.018).powi(2)).exp()
}
/// The autocorrelation resolves 5 ms per beat, which drifts within a few bars.
/// Search around it for the steady grid that meets the most attack energy.
/// Start with a short excerpt so a long one cannot slip by a whole beat.
fn fit(attacks: &[Transient], coarse: f32, seconds: f32) -> (f32, f32) {
    let (mut period, mut phase) = (coarse, 0.);
    let mut span = (coarse * 8.).min(seconds);
    let mut reach = 0.025f32;
    loop {
        let used: Vec<_> = attacks.iter().filter(|a| a.second <= span).collect();
        let mut best = (-1., period, phase);
        let centre = period;
        for i in -40..=40 {
            let p = centre * (1. + reach * i as f32 / 40.);
            for a in used.iter().take(12) {
                let start = a.second % p;
                let total = used
                    .iter()
                    .map(|b| {
                        let d = (b.second - start) / p;
                        b.strength * near((d - d.round()) * p)
                    })
                    .sum::<f32>();
                if total > best.0 {
                    best = (total, p, start);
                }
            }
        }
        (_, period, phase) = best;
        if span >= seconds {
            break;
        }
        // Doubling the excerpt halves the error the next pass must cover.
        span = (span * 2.).min(seconds);
        reach = (reach * 0.5).max(0.003);
    }
    // Finish with a weighted line through the attacks that landed on beats.
    let (mut w, mut x, mut y, mut xx, mut xy) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for a in attacks {
        let n = ((a.second - phase) / period).round();
        let v = (a.strength * near(a.second - phase - n * period)) as f64;
        let (n, t) = (n as f64, a.second as f64);
        w += v;
        x += v * n;
        y += v * t;
        xx += v * n * n;
        xy += v * n * t;
    }
    let det = w * xx - x * x;
    if det > 1e-6 {
        let slope = (w * xy - x * y) / det;
        if (slope as f32 / period - 1.).abs() < 0.01 {
            return (slope as f32, ((y - slope * x) / w) as f32);
        }
    }
    (period, phase)
}
/// Walk the grid outwards and lean towards attacks, so a player who drifts is
/// followed while syncopation and stray hits barely move the pulse.
fn follow(attacks: &[Transient], period: f32, phase: f32, seconds: f32) -> Vec<f32> {
    let mut beats = Vec::new();
    let mut local = period;
    let first = phase.rem_euclid(period);
    let mut at = if first > period - 0.01 { 0. } else { first };
    while at < seconds {
        let i = attacks.partition_point(|a| a.second < at - 0.07);
        let hit = attacks[i..]
            .iter()
            .take_while(|a| a.second < at + 0.07)
            .max_by(|a, b| {
                let v = |a: &Transient| a.strength * near((a.second - at) * 0.4);
                v(a).total_cmp(&v(b))
            });
        if let Some(a) = hit {
            let error = a.second - at;
            at += error * 0.6;
            local = (local + error * 0.12).clamp(period * 0.94, period * 1.06);
        } else {
            local += (period - local) * 0.2;
        }
        if at >= 0. {
            beats.push(at);
        }
        at += local;
    }
    beats
}

/// Estimated key such as "F minor" with 0 to 1 confidence.
pub fn key(frames: &[Frame], rate: u32) -> Option<(String, f32)> {
    let b = Bank::new(rate, 120);
    let mut chroma = [0f32; 12];
    for i in (0..frames.len()).step_by(b.n / 4) {
        let z = b.read(frames, i as isize);
        let m: Vec<_> = (0..=b.n / 2)
            .map(|k| z[0][k].norm() + z[1][k].norm())
            .collect();
        for k in 1..m.len() - 1 {
            if m[k] <= m[k - 1] || m[k] <= m[k + 1] {
                continue;
            }
            let delta = 0.5 * (m[k - 1] - m[k + 1]) / (m[k - 1] + m[k + 1] - 2. * m[k]);
            let hz = (k as f32 + delta) * rate as f32 / b.n as f32;
            if (50.0..=4000.).contains(&hz) {
                let note = (69. + 12. * (hz / 440.).log2()).round() as usize;
                chroma[note % 12] += m[k]
            }
        }
    }
    let names = [
        "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
    ];
    let &(root, minor, fit) = rank_keys(&chroma).first()?;
    let mode = if minor { "minor" } else { "major" };
    Some((
        format!("{} {mode}", names[usize::from(root)]),
        fit.clamp(0., 1.),
    ))
}

/// Every key as (root, minor, fit), best first. Silence fits none.
pub fn rank_keys(chroma: &[f32; 12]) -> Vec<(u8, bool, f32)> {
    let mean = chroma.iter().sum::<f32>() / 12.;
    let mut scores = Vec::new();
    if mean == 0. {
        return scores;
    }
    for (minor, profile) in [
        (
            false,
            [
                6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
            ],
        ),
        (
            true,
            [
                6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
            ],
        ),
    ] {
        let avg = profile.iter().sum::<f32>() / 12.;
        for root in 0..12u8 {
            let (mut xy, mut xx, mut yy) = (0., 0., 0.);
            for k in 0..12 {
                let x = chroma[(k + usize::from(root)) % 12] - mean;
                let y = profile[k] - avg;
                xy += x * y;
                xx += x * x;
                yy += y * y
            }
            scores.push((root, minor, xy / (xx * yy).sqrt().max(1e-15)))
        }
    }
    scores.sort_by(|a, b| b.2.total_cmp(&a.2));
    scores
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Pitch {
    pub second: f32,
    /// Fractional MIDI pitch. None when unvoiced.
    pub midi: Option<f32>,
    pub confidence: f32,
}
/// Monophonic pitch every 10 ms.
pub fn pitch(frames: &[Frame], rate: u32) -> Vec<Pitch> {
    track(frames, rate, &|| false).unwrap_or_default()
}
pub(super) fn track(frames: &[Frame], rate: u32, cancel: Cancel) -> Option<Vec<Pitch>> {
    let stride = (rate as usize / 8000).max(1);
    let r = rate as f32 / stride as f32;
    let x: Vec<_> = mono(frames)
        .chunks(stride)
        .map(|s| s.iter().sum::<f32>() / s.len() as f32)
        .collect();
    let size = (r / 55.) as usize;
    let mut out = Vec::new();
    for i in 0..(frames.len() * 100).div_ceil(rate as usize) {
        if cancel() {
            return None;
        }
        let second = i as f32 * 0.01;
        let a = ((second * r) as usize)
            .saturating_sub(size)
            .min(x.len().saturating_sub(size * 2));
        let n = size.min(x.len() / 2);
        let mut d = vec![1.; n];
        let mut sum = 0.;
        let mut found = None;
        for lag in 1..n {
            let diff = x[a..a + n]
                .iter()
                .zip(&x[a + lag..])
                .map(|(u, v)| (u - v) * (u - v))
                .sum::<f32>();
            sum += diff;
            if sum > 1e-9 {
                d[lag] = diff * lag as f32 / sum
            }
            if lag > 2 && lag > (r / 1300.) as usize && d[lag - 1] < 0.18 && d[lag] >= d[lag - 1] {
                found = Some(lag - 1);
                break;
            }
        }
        let mut confidence = 0.;
        let midi = found.map(|k| {
            confidence = 1. - d[k];
            let delta = 0.5 * (d[k - 1] - d[k + 1]) / (d[k - 1] + d[k + 1] - 2. * d[k]).max(1e-9);
            69. + 12. * (r / (k as f32 + delta) / 440.).log2()
        });
        out.push(Pitch {
            second,
            midi,
            confidence,
        })
    }
    Some(out)
}

/// Stretches quieter than `threshold_db` for at least `min_seconds`, as
/// (start, end) seconds.
pub fn silences(
    frames: &[Frame],
    rate: u32,
    threshold_db: f32,
    min_seconds: f32,
) -> Vec<(f32, f32)> {
    let threshold = 10f32.powf(threshold_db / 20.);
    let mut out = Vec::new();
    let mut first = 0;
    for i in 0..=frames.len() {
        if i == frames.len() || peak(frames[i]) >= threshold {
            if i > first && (i - first) as f32 >= rate as f32 * min_seconds {
                out.push((first as f32 / rate as f32, i as f32 / rate as f32))
            }
            first = i + 1
        }
    }
    out
}

/// Warp map aligning `take` to `guide`: (take second, guide second) pairs,
/// strictly increasing in both, from the shapes of their attacks and energy.
/// The recordings can have different sample rates.
pub fn align(
    take: &[Frame],
    rate: u32,
    guide: &[Frame],
    guide_rate: u32,
    cancel: Cancel,
) -> Vec<(f32, f32)> {
    if take.is_empty() || guide.is_empty() || cancel() {
        return vec![];
    }
    let (rate, guide_rate) = (rate.max(1) as usize, guide_rate.max(1) as usize);
    // Both are cut into steps of the same duration, counted in frames of the take.
    let hop = (rate / 100)
        .max(take.len().div_ceil(4000))
        .max((guide.len() * rate).div_ceil(guide_rate * 4000))
        .max(1);
    let features = |x: &[Frame], own: usize| {
        let edge = |i: usize| (i * hop * own / rate).min(x.len());
        let mut e: Vec<_> = (0..)
            .map(|i| &x[edge(i)..edge(i + 1).max(edge(i) + 1).min(x.len())])
            .take_while(|s| !s.is_empty())
            .map(|s| (s.iter().flatten().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt())
            .collect();
        let max = e.iter().copied().fold(1e-9, f32::max);
        let mut last = 0.;
        e.iter_mut()
            .map(|v| {
                *v /= max;
                let flux = (*v - last).max(0.);
                last = *v;
                (*v, flux)
            })
            .collect::<Vec<_>>()
    };
    let x = features(take, rate);
    let y = features(guide, guide_rate);
    let w = y.len() + 1;
    let mut path = vec![0u8; w * (x.len() + 1)];
    let mut row = vec![f32::INFINITY; w];
    row[0] = 0.;
    for (i, a) in x.iter().enumerate() {
        if cancel() {
            return vec![];
        }
        let mut next = vec![f32::INFINITY; w];
        for (j, b) in y.iter().enumerate() {
            let mut best = row[j];
            let mut dir = 0;
            if row[j + 1] + 0.04 < best {
                best = row[j + 1] + 0.04;
                dir = 1
            }
            if next[j] + 0.04 < best {
                best = next[j] + 0.04;
                dir = 2
            }
            next[j + 1] = best + (a.0 - b.0).abs() + 3. * (a.1 - b.1).abs();
            path[(i + 1) * w + j + 1] = dir;
        }
        row = next;
    }
    let (mut i, mut j) = (x.len(), y.len());
    let r = rate as f32;
    let mut out = vec![(
        take.len() as f32 / r,
        guide.len() as f32 / guide_rate as f32,
    )];
    while i > 0 && j > 0 {
        let dir = path[i * w + j];
        if dir != 2 {
            i -= 1
        }
        if dir != 1 {
            j -= 1
        }
        let p = ((i * hop) as f32 / r, (j * hop) as f32 / r);
        let last = out[out.len() - 1];
        if i > 0
            && j > 0
            && last.0 > p.0
            && last.1 > p.1
            && (x[i.min(x.len() - 1)].1 > 0.1 || last.0 - p.0 > 0.15)
        {
            out.push(p)
        }
    }
    out.push((0., 0.));
    out.reverse();
    out
}

#[test]
fn align_accepts_different_sample_rates() {
    let hits = |rate: u32, shift: f32| {
        let mut x = vec![[0.; 2]; rate as usize * 3];
        for t in [0.3, 0.8, 1.1, 1.9, 2.4] {
            let at = ((t + shift) * rate as f32) as usize;
            for (n, f) in x[at..at + rate as usize / 20].iter_mut().enumerate() {
                *f = [(n as f32 * 0.3).sin() * (1. - n as f32 * 20. / rate as f32); 2];
            }
        }
        x
    };
    for (a, b) in [(44_100, 48_000), (48_000, 44_100), (48_000, 48_000)] {
        let map = align(&hits(a, 0.05), a, &hits(b, 0.), b, &|| false);
        for t in [0.3_f32, 0.8, 1.1, 1.9, 2.4] {
            let near = map
                .iter()
                .min_by(|p, q| (p.1 - t).abs().total_cmp(&(q.1 - t).abs()))
                .unwrap();
            assert!((near.1 - t).abs() < 0.011, "{near:?}");
            assert!((near.0 - near.1 - 0.05).abs() < 0.0101, "{near:?}");
        }
    }
}
