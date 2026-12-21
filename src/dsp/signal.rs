//! Building blocks for one channel of audio. Producer's scripts combine them to
//! synthesize, filter and place sounds in a space, so each does one plain thing
//! and runs far faster than the same loop in a script.
use rustfft::{FftPlanner, num_complex::Complex};
use std::f32::consts::{PI, TAU};

/// Transforms in place at any length. The inverse is scaled, so a round trip returns the input.
pub fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let mut bins: Vec<_> = re
        .iter()
        .zip(im.iter())
        .map(|(&a, &b)| Complex::new(a, b))
        .collect();
    let mut planner = FftPlanner::new();
    let n = bins.len();
    if n == 0 {
        return;
    }
    if inverse {
        planner.plan_fft_inverse(n).process(&mut bins);
    } else {
        planner.plan_fft_forward(n).process(&mut bins);
    }
    let scale = if inverse { 1. / n as f32 } else { 1. };
    for (z, (a, b)) in bins.iter().zip(re.iter_mut().zip(im)) {
        *a = z.re * scale;
        *b = z.im * scale;
    }
}

/// Full linear convolution, for rooms, bodies, cabinets and resonators.
pub fn convolve(x: &[f32], response: &[f32]) -> Vec<f32> {
    if x.is_empty() || response.is_empty() {
        return vec![];
    }
    let len = x.len() + response.len() - 1;
    let n = len.next_power_of_two();
    let spectrum = |v: &[f32]| {
        let (mut re, mut im) = (v.to_vec(), vec![0.; n]);
        re.resize(n, 0.);
        fft(&mut re, &mut im, false);
        (re, im)
    };
    let ((mut a, mut b), (c, d)) = (spectrum(x), spectrum(response));
    for i in 0..n {
        (a[i], b[i]) = (a[i] * c[i] - b[i] * d[i], a[i] * d[i] + b[i] * c[i]);
    }
    fft(&mut a, &mut b, true);
    a.truncate(len);
    a
}

/// A control that holds one value or glides through evenly spaced ones.
fn at(curve: &[f32], position: f32) -> f32 {
    let x = position.clamp(0., 1.) * (curve.len() - 1) as f32;
    let i = x as usize;
    let next = curve[(i + 1).min(curve.len() - 1)];
    curve[i] + (next - curve[i]) * (x - i as f32)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Filter {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    Peak,
    LowShelf,
    HighShelf,
    AllPass,
}
impl Filter {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "low_pass" => Self::LowPass,
            "high_pass" => Self::HighPass,
            "band_pass" => Self::BandPass,
            "notch" => Self::Notch,
            "peak" => Self::Peak,
            "low_shelf" => Self::LowShelf,
            "high_shelf" => Self::HighShelf,
            "all_pass" => Self::AllPass,
            _ => return None,
        })
    }
    /// Normalized biquad coefficients [b0, b1, b2, a1, a2].
    fn coefficients(self, hz: f32, q: f32, gain_db: f32, rate: f32) -> [f32; 5] {
        let w = TAU * hz.clamp(1., rate * 0.49) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2. * q.max(0.01));
        let g = 10f32.powf(gain_db / 40.);
        let shelf = 2. * g.sqrt() * alpha;
        let (b, a) = match self {
            Self::LowPass => (
                [(1. - cos) / 2., 1. - cos, (1. - cos) / 2.],
                [1. + alpha, -2. * cos, 1. - alpha],
            ),
            Self::HighPass => (
                [(1. + cos) / 2., -1. - cos, (1. + cos) / 2.],
                [1. + alpha, -2. * cos, 1. - alpha],
            ),
            Self::BandPass => ([alpha, 0., -alpha], [1. + alpha, -2. * cos, 1. - alpha]),
            Self::Notch => ([1., -2. * cos, 1.], [1. + alpha, -2. * cos, 1. - alpha]),
            Self::AllPass => (
                [1. - alpha, -2. * cos, 1. + alpha],
                [1. + alpha, -2. * cos, 1. - alpha],
            ),
            Self::Peak => (
                [1. + alpha * g, -2. * cos, 1. - alpha * g],
                [1. + alpha / g, -2. * cos, 1. - alpha / g],
            ),
            Self::LowShelf => (
                [
                    g * ((g + 1.) - (g - 1.) * cos + shelf),
                    2. * g * ((g - 1.) - (g + 1.) * cos),
                    g * ((g + 1.) - (g - 1.) * cos - shelf),
                ],
                [
                    (g + 1.) + (g - 1.) * cos + shelf,
                    -2. * ((g - 1.) + (g + 1.) * cos),
                    (g + 1.) + (g - 1.) * cos - shelf,
                ],
            ),
            Self::HighShelf => (
                [
                    g * ((g + 1.) + (g - 1.) * cos + shelf),
                    -2. * g * ((g - 1.) + (g + 1.) * cos),
                    g * ((g + 1.) + (g - 1.) * cos - shelf),
                ],
                [
                    (g + 1.) - (g - 1.) * cos + shelf,
                    2. * ((g - 1.) - (g + 1.) * cos),
                    (g + 1.) - (g - 1.) * cos - shelf,
                ],
            ),
        };
        [b[0], b[1], b[2], a[1], a[2]].map(|x| x / a[0])
    }
    /// `hz` holds one frequency, or evenly spaced ones for a sweep.
    pub fn run(self, x: &mut [f32], hz: &[f32], q: f32, gain_db: f32, rate: u32) {
        const STEP: usize = 32;
        if hz.is_empty() {
            return;
        }
        let length = x.len().max(1) as f32;
        let (mut u, mut v) = (0., 0.);
        for (i, block) in x.chunks_mut(STEP).enumerate() {
            let hz = at(hz, (i * STEP) as f32 / length);
            let [b0, b1, b2, a1, a2] = self.coefficients(hz, q, gain_db, rate as f32);
            for s in block {
                let y = b0 * *s + u;
                u = b1 * *s - a1 * y + v;
                v = b2 * *s - a2 * y;
                *s = y;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wave {
    Sine,
    Triangle,
    Saw,
    Square,
}
impl Wave {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "sine" => Self::Sine,
            "triangle" => Self::Triangle,
            "saw" => Self::Saw,
            "square" => Self::Square,
            _ => return None,
        })
    }
    /// `hz` holds one frequency, or evenly spaced ones for a glide or vibrato.
    pub fn run(self, len: usize, hz: &[f32], rate: u32) -> Vec<f32> {
        if hz.is_empty() {
            return vec![0.; len];
        }
        // Rounds the corners of a jump, which removes most of the aliasing.
        let blep = |t: f32, dt: f32| {
            if t < dt {
                let x = t / dt;
                x + x - x * x - 1.
            } else if t > 1. - dt {
                let x = (t - 1.) / dt;
                x * x + x + x + 1.
            } else {
                0.
            }
        };
        let mut phase = 0f64;
        (0..len)
            .map(|i| {
                let dt = (at(hz, i as f32 / len as f32) / rate as f32).clamp(0., 0.49);
                let t = phase as f32;
                phase = (phase + dt as f64).fract();
                match self {
                    Self::Sine => (TAU * t).sin(),
                    Self::Triangle => 4. * (t - 0.5).abs() - 1.,
                    Self::Saw => 2. * t - 1. - blep(t, dt),
                    Self::Square => {
                        let half = (t + 0.5).fract();
                        (if t < 0.5 { 1. } else { -1. }) + blep(t, dt) - blep(half, dt)
                    }
                }
            })
            .collect()
    }
}

/// Repeatable noise. `tilt` is 0 for white, 1 for pink and 2 for brown.
pub fn noise(len: usize, seed: u64, tilt: u8) -> Vec<f32> {
    let mut state = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut white = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1 << 23) as f32 - 1.
    };
    match tilt {
        0 => (0..len).map(|_| white()).collect(),
        1 => {
            // Paul Kellet's economy filter, within 0.5 dB of -3 dB per octave.
            let mut b = [0f32; 3];
            (0..len)
                .map(|_| {
                    let w = white();
                    b[0] = 0.99765 * b[0] + w * 0.099046;
                    b[1] = 0.963 * b[1] + w * 0.2965164;
                    b[2] = 0.57 * b[2] + w * 1.0526913;
                    (b[0] + b[1] + b[2] + w * 0.1848) * 0.2
                })
                .collect()
        }
        _ => {
            let mut y = 0f32;
            (0..len)
                .map(|_| {
                    y = (y + 0.02 * white()) / 1.02;
                    y * 3.5
                })
                .collect()
        }
    }
}

/// Reads `x` at `speed` times its rate, like tape: 2 is an octave up in half the time.
pub fn resample(x: &[f32], speed: f64) -> Vec<f32> {
    const HALF: isize = 16;
    if x.is_empty() || !speed.is_finite() || speed <= 0. {
        return vec![];
    }
    let cutoff = (1. / speed).min(1.) as f32;
    let len = (x.len() as f64 / speed).round() as usize;
    (0..len)
        .map(|i| {
            let position = i as f64 * speed;
            let base = position.floor() as isize;
            let offset = (position - base as f64) as f32;
            (1 - HALF..=HALF)
                .filter_map(|k| {
                    let s = *x.get(usize::try_from(base + k).ok()?)?;
                    let d = k as f32 - offset;
                    let sinc = if d.abs() < 1e-5 {
                        cutoff
                    } else {
                        (PI * d * cutoff).sin() / (PI * d)
                    };
                    let window = 0.5 + 0.5 * (PI * d / HALF as f32).cos();
                    Some(s * sinc * window)
                })
                .sum()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: u32 = 48_000;
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn transforms_and_convolution_keep_the_signal() {
        let x = noise(1000, 7, 0);
        let (mut re, mut im) = (x.clone(), vec![0.; 1000]);
        fft(&mut re, &mut im, false);
        fft(&mut re, &mut im, true);
        assert!(x.iter().zip(&re).all(|(a, b)| (a - b).abs() < 1e-4));
        // An echo is the simplest room: the sound, and a quieter copy later.
        let y = convolve(&x, &[1., 0., 0., 0.5]);
        assert_eq!(y.len(), 1003);
        assert!((y[10] - x[10] - 0.5 * x[7]).abs() < 1e-3);
    }
    #[test]
    fn filters_pass_and_stop_the_right_side() {
        let level = |kind: Filter, hz: f32| {
            let mut x = Wave::Sine.run(RATE as usize, &[hz], RATE);
            kind.run(&mut x, &[1000.], 0.707, 12., RATE);
            20. * (rms(&x[4800..]) / 0.5f32.sqrt()).log10()
        };
        assert!(level(Filter::LowPass, 100.).abs() < 0.2 && level(Filter::LowPass, 8000.) < -30.);
        assert!(level(Filter::HighPass, 8000.).abs() < 0.3 && level(Filter::HighPass, 100.) < -35.);
        assert!((level(Filter::Peak, 1000.) - 12.).abs() < 0.2);
        assert!((level(Filter::LowShelf, 40.) - 12.).abs() < 0.3);
        assert!((level(Filter::HighShelf, 15000.) - 12.).abs() < 0.5);
        assert!(level(Filter::AllPass, 1000.).abs() < 0.1 && level(Filter::Notch, 1000.) < -40.);
    }
    #[test]
    fn oscillators_noise_and_tape_speed_are_in_tune() {
        let crossings = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        for wave in [Wave::Sine, Wave::Triangle, Wave::Saw, Wave::Square] {
            let x = wave.run(RATE as usize, &[440.], RATE);
            assert!(crossings(&x).abs_diff(440) <= 1, "{wave:?}");
            assert!(x.iter().all(|v| v.abs() <= 1.01), "{wave:?}");
        }
        let up = resample(&Wave::Sine.run(RATE as usize, &[440.], RATE), 2.);
        assert_eq!(up.len(), RATE as usize / 2);
        assert!(crossings(&up).abs_diff(440) <= 1 && (rms(&up) - 0.707).abs() < 0.01);
        for tilt in 0..3 {
            let x = noise(RATE as usize, 1, tilt);
            assert_eq!(x, noise(RATE as usize, 1, tilt));
            assert!(rms(&x) > 0.05 && x.iter().all(|v| v.abs() < 2.));
        }
    }
}
