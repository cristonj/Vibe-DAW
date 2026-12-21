//! Noise reduction and repair of damaged recordings.
use super::*;

/// Spectral noise reduction. `noise` is a (start, end) range in seconds that
/// holds only noise; without it the quietest frames are used. `amount` 0 to 1.
pub fn denoise(
    frames: &[Frame],
    rate: u32,
    noise: Option<(f32, f32)>,
    amount: f32,
    cancel: Cancel,
) -> Option<Vec<Frame>> {
    if cancel() {
        return None;
    }
    if amount == 0. {
        return Some(frames.to_vec());
    }
    let b = Bank::new(rate, 22);
    let mut profile = vec![0.; b.n / 2 + 1];
    let mut windows = Vec::new();
    for i in b.centers(frames.len()).filter(|&i| i < frames.len()) {
        if cancel() {
            return None;
        }
        let t = i as f32 / rate as f32;
        if noise.is_none_or(|(a, e)| t >= a && t < e) {
            let slice = &frames[i.saturating_sub(b.n / 2)..(i + b.n / 2).min(frames.len())];
            windows.push((
                slice.iter().flatten().map(|v| v * v).sum::<f32>() / slice.len() as f32,
                i,
            ));
        }
    }
    if noise.is_none() {
        windows.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        windows.truncate((windows.len() / 6).max(1))
    }
    for &(_, i) in &windows {
        if cancel() {
            return None;
        }
        let z = b.read(frames, i as isize);
        for (k, p) in profile.iter_mut().enumerate() {
            *p += (z[0][k].norm_sqr() + z[1][k].norm_sqr()) / windows.len() as f32
        }
    }
    let mut y = vec![[0.; 2]; frames.len()];
    for i in b.centers(y.len()) {
        if cancel() {
            return None;
        }
        let mut z = b.read(frames, i as isize);
        for (k, &p) in profile.iter().enumerate() {
            let v = z[0][k].norm_sqr() + z[1][k].norm_sqr();
            let gain = 1. - amount * (2. * p / (v + 1e-15)).min(0.96);
            for a in &mut z {
                a[k] *= gain
            }
        }
        b.add(&mut y, i, z)
    }
    Some(y)
}
/// Replace short clicks and pops by interpolation.
pub fn declick(frames: &[Frame], rate: u32, sensitivity: f32) -> Vec<Frame> {
    let mut y = frames.to_vec();
    let width = (rate as usize / 1000).max(2);
    for c in 0..2 {
        let mut i = 1;
        while i + 1 < frames.len() {
            let a = y[i - 1][c];
            let slope = (a - y[i.saturating_sub(2)][c]).abs();
            let jump = frames[i][c] - a;
            if jump.abs() > (0.02 + slope) * (7. - 6. * sensitivity) {
                for j in i + 1..(i + width).min(frames.len()) {
                    let b = frames[j][c];
                    if (b - frames[j - 1][c]) * jump < -0.25 * jump * jump
                        && (b - a).abs() < jump.abs() * 0.6
                    {
                        for (k, frame) in y[i..j].iter_mut().enumerate() {
                            frame[c] = a + (b - a) * (k + 1) as f32 / (j + 1 - i) as f32
                        }
                        i = j;
                        break;
                    }
                }
            }
            i += 1
        }
    }
    y
}
/// Extrapolate the slopes on both sides of each clipped plateau.
pub fn declip(frames: &[Frame]) -> Vec<Frame> {
    let mut y = frames.to_vec();
    for c in 0..2 {
        let limit = frames.iter().map(|v| v[c].abs()).fold(0., f32::max).min(1.);
        let mut i = 1;
        while i + 1 < frames.len() {
            let a = frames[i][c];
            if a.abs() < limit * 0.9999 || a == 0. {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < frames.len() && frames[j][c] * a.signum() >= limit * 0.9999 {
                j += 1
            }
            if j < frames.len() && (j > i + 1 || a.abs() >= 0.999) {
                let left = frames[i - 1][c];
                let right = frames[j][c];
                let span = (j + 1 - i) as f32;
                for (k, frame) in y[i..j].iter_mut().enumerate() {
                    let t = (k + 1) as f32 / span;
                    let lift = ((a - left) * (1. - t) + (a - right) * t) * span * t * (1. - t);
                    frame[c] = a + lift.clamp(-limit, limit);
                }
            }
            i = j;
        }
    }
    let scale = y.iter().copied().map(peak).fold(1., f32::max);
    for v in y.iter_mut().flatten() {
        *v /= scale
    }
    y
}
pub fn dehum(frames: &[Frame], rate: u32, hz: Option<f32>) -> Vec<Frame> {
    let r = rate as f32;
    let fundamental = hz.unwrap_or_else(|| {
        let power = |f: f32| {
            frames
                .iter()
                .take(rate as usize * 2)
                .enumerate()
                .map(|(i, v)| C::from_polar(v[0] + v[1], TAU * f * i as f32 / r))
                .sum::<C>()
                .norm_sqr()
        };
        if power(50.) > power(60.) { 50. } else { 60. }
    });
    let mut y = frames.to_vec();
    for h in 1..=8 {
        let angle = TAU * fundamental * h as f32 / r;
        if angle >= PI {
            break;
        }
        let a = angle.sin() / 60.;
        for c in 0..2 {
            let (mut u, mut v) = (0., 0.);
            for f in &mut y {
                let out = (f[c] + u) / (1. + a);
                u = v + 2. * angle.cos() * (out - f[c]);
                v = f[c] - (1. - a) * out;
                f[c] = out
            }
        }
    }
    y
}
pub fn deess(frames: &[Frame], rate: u32, amount: f32) -> Vec<Frame> {
    let mut low = [0.; 2];
    let mut env = 0f32;
    let a = (-TAU * 5000. / rate as f32).exp();
    let release = (-50. / rate as f32).exp();
    frames
        .iter()
        .map(|&f| {
            let high = std::array::from_fn(|c| {
                low[c] = a * low[c] + (1. - a) * f[c];
                f[c] - low[c]
            });
            env = (env * release).max(peak(high));
            let g = amount * (env / (0.015 + peak(low))).min(1.);
            std::array::from_fn(|c| f[c] - g * high[c])
        })
        .collect()
}
pub fn debreath(frames: &[Frame], rate: u32, reduction_db: f32) -> Vec<Frame> {
    let max = frames.iter().copied().map(peak).fold(0., f32::max);
    let mut env = 0f32;
    let release = (-25. / rate as f32).exp();
    let floor = 10f32.powf(-reduction_db.abs() / 20.);
    frames
        .iter()
        .map(|&f| {
            env = (env * release).max(peak(f));
            let g = floor + (1. - floor) * (env / (0.12 * max + 1e-9)).powi(2).min(1.);
            f.map(|v| v * g)
        })
        .collect()
}
pub fn dc(frames: &[Frame]) -> Vec<Frame> {
    let avg: Frame = std::array::from_fn(|c| {
        (frames.iter().map(|v| v[c] as f64).sum::<f64>() / frames.len().max(1) as f64) as f32
    });
    frames
        .iter()
        .map(|f| [f[0] - avg[0], f[1] - avg[1]])
        .collect()
}
