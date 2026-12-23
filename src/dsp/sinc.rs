//! Band-limited reads between samples: a windowed sinc in 1,024 phases.
use super::*;
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
};

pub(crate) const TAPS: usize = 32;
/// Samples used before the one at the position. The rest follow it.
pub(crate) const BEFORE: usize = 15;
const PHASES: usize = 1024;

/// Weights for every phase between two samples, for one cutoff.
pub(crate) struct Kernel(Vec<[f32; TAPS]>);
// The shared cache makes equal kernels the same object.
impl PartialEq for Kernel {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
impl Kernel {
    /// The Hann window the offline stretch uses. `cutoff` is a share of the
    /// input's Nyquist frequency.
    pub fn hann(cutoff: f32) -> Self {
        Self::new(cutoff, |d| 0.5 + 0.5 * (PI * d / 16.).cos())
    }
    /// Images stay about 80 dB down, for reads that are heard as they are.
    fn kaiser(cutoff: f32) -> Self {
        const BETA: f32 = 7.8;
        let bessel = |x: f32| {
            let (mut sum, mut term) = (1f32, 1f32);
            for k in 1..30 {
                term *= (x / 2. / k as f32).powi(2);
                sum += term;
            }
            sum
        };
        let top = bessel(BETA);
        Self::new(cutoff, |d| {
            bessel(BETA * (1. - (d / 16.).powi(2)).max(0.).sqrt()) / top
        })
    }
    fn new(cutoff: f32, window: impl Fn(f32) -> f32) -> Self {
        let row = |p| {
            let mut taps = std::array::from_fn(|j| {
                let d = j as f32 - BEFORE as f32 - p as f32 / PHASES as f32;
                let a = PI * d * cutoff;
                let sinc = if a.abs() < 1e-6 { 1. } else { a.sin() / a };
                sinc * window(d)
            });
            let sum = taps.iter().sum::<f32>();
            for v in &mut taps {
                *v /= sum
            }
            taps
        };
        Self((0..=PHASES).map(row).collect())
    }
    /// The kernel for reading `ratio` input samples per output sample. Reading
    /// faster folds the top of the spectrum down, so that part is left out.
    pub fn get(ratio: f64) -> Arc<Self> {
        static KERNELS: OnceLock<Mutex<BTreeMap<u32, Arc<Kernel>>>> = OnceLock::new();
        // Quarter tones, up to ten octaves.
        let step = (24. * ratio.max(1.).log2() - 1e-6).ceil().clamp(0., 240.) as u32;
        let mut kernels = KERNELS.get_or_init(Default::default).lock().unwrap();
        kernels
            .entry(step)
            .or_insert_with(|| Arc::new(Self::kaiser(2f32.powf(step as f32 / -24.))))
            .clone()
    }
    /// The stored phase closest to a fraction of a sample.
    pub fn nearest(&self, frac: f64) -> &[f32; TAPS] {
        &self.0[(frac * PHASES as f64).round() as usize]
    }
    /// The value `frac` samples after `x[BEFORE]`.
    #[inline]
    pub fn read(&self, x: &[Frame; TAPS], frac: f64) -> Frame {
        let phase = frac * PHASES as f64;
        let i = (phase as usize).min(PHASES - 1);
        let t = (phase - i as f64) as f32;
        let (a, b) = (&self.0[i], &self.0[i + 1]);
        // Separate sums let the compiler use vector registers.
        let mut sums = [[0f32; 2]; 8];
        for k in 0..TAPS / 8 {
            for (j, sum) in sums.iter_mut().enumerate() {
                let n = k * 8 + j;
                let w = a[n] + (b[n] - a[n]) * t;
                sum[0] += x[n][0] * w;
                sum[1] += x[n][1] * w;
            }
        }
        sums.iter().fold([0.; 2], |y, s| [y[0] + s[0], y[1] + s[1]])
    }
}
