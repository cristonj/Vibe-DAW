//! Offline analysis and processing of recordings. Nothing here runs in the
//! device callback. Functions are pure and deterministic, take stereo frames
//! with their sample rate, and poll `cancel` often enough to stop within a
//! fraction of a second.
#![allow(dead_code)]
pub mod analysis;
pub mod drums;
pub mod live;
pub mod repair;
pub mod separate;
pub mod signal;
pub(crate) mod sinc;
pub mod stretch;
pub mod transcribe;
pub mod tune;

pub type Frame = [f32; 2];
/// Polled by long jobs. Return true to abandon the work.
pub type Cancel<'a> = &'a dyn Fn() -> bool;

use rustfft::{Fft, FftPlanner, num_complex::Complex32 as C};
use std::{
    f32::consts::{PI, TAU},
    sync::Arc,
};
mod cache;
#[cfg(test)]
mod tests;
struct Bank {
    n: usize,
    w: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    inv: Arc<dyn Fft<f32>>,
}
impl Bank {
    fn new(rate: u32, ms: usize) -> Arc<Self> {
        let n = (rate as usize * ms / 1000).max(32).next_power_of_two();
        // Window and forward/inverse FFT plans depend only on the power-of-two size.
        static BANKS: [std::sync::OnceLock<Arc<Bank>>; usize::BITS as usize] =
            [const { std::sync::OnceLock::new() }; usize::BITS as usize];
        BANKS[n.trailing_zeros() as usize]
            .get_or_init(|| {
                let mut p = FftPlanner::new();
                Arc::new(Self {
                    n,
                    w: (0..n)
                        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos())
                        .collect(),
                    fft: p.plan_fft_forward(n),
                    inv: p.plan_fft_inverse(n),
                })
            })
            .clone()
    }
    fn read(&self, x: &[Frame], center: isize) -> [Vec<C>; 2] {
        let mut bins = std::array::from_fn(|_| vec![C::default(); self.n]);
        self.read_into(x, center, &mut bins, &mut self.scratch());
        bins
    }
    fn scratch(&self) -> Vec<C> {
        let n = self
            .fft
            .get_inplace_scratch_len()
            .max(self.inv.get_inplace_scratch_len());
        vec![C::default(); n]
    }
    fn read_into(&self, x: &[Frame], center: isize, bins: &mut [Vec<C>; 2], scratch: &mut [C]) {
        let start = center - self.n as isize / 2;
        for (c, v) in bins.iter_mut().enumerate() {
            for (i, (z, w)) in v.iter_mut().zip(&self.w).enumerate() {
                *z = C::new(
                    *w * x.get((start + i as isize) as usize).map_or(0., |f| f[c]),
                    0.,
                )
            }
            self.fft.process_with_scratch(v, scratch);
        }
    }
    fn add(&self, y: &mut [Frame], center: usize, mut bins: [Vec<C>; 2]) {
        self.invert(&mut bins, &mut self.scratch());
        self.overlap(y, center, &bins)
    }
    fn invert(&self, bins: &mut [Vec<C>; 2], scratch: &mut [C]) {
        for v in bins {
            for k in 1..self.n / 2 {
                v[self.n - k] = v[k].conj()
            }
            self.inv.process_with_scratch(v, scratch);
        }
    }
    fn overlap(&self, y: &mut [Frame], center: usize, bins: &[Vec<C>; 2]) {
        for (c, v) in bins.iter().enumerate() {
            for (i, z) in v.iter().enumerate() {
                if let Some(f) = y.get_mut((center + i).wrapping_sub(self.n / 2)) {
                    f[c] += z.re * self.w[i] / (1.5 * self.n as f32)
                }
            }
        }
    }
    fn centers(&self, len: usize) -> impl Iterator<Item = usize> {
        (0..len + self.n / 2).step_by(self.n / 4)
    }
}
fn db(v: f32) -> f32 {
    20. * v.max(1e-6).log10()
}
fn peak(f: Frame) -> f32 {
    f[0].abs().max(f[1].abs())
}
fn mono(x: &[Frame]) -> Vec<f32> {
    let side = x.iter().map(|f| f[0] * f[1]).sum::<f32>() < 0.;
    x.iter()
        .map(|f| 0.5 * (f[0] + if side { -f[1] } else { f[1] }))
        .collect()
}
