//! The network, one step at a time. Every layer remembers only the steps it
//! looks back on, so the work stays inside the processor's cache.
use super::ear::{CLUES, KEYS};

/// Steps and keys that one layer weighs around each point.
const TAPS: usize = 7;
const REACH: usize = 49;
/// Channels, which `taps` keeps in registers all at once.
const WIDE: usize = 64;
/// Hidden numbers inside a layer.
const DEEP: usize = 128;
/// Steps between the taps of each layer.
const APART: [usize; 8] = [1, 2, 4, 8, 16, 1, 2, 4];
/// Answers come in blocks this wide.
const LANE: usize = 16;

/// Eight numbers at once.
trait Eight: Copy {
    fn all(v: f32) -> Self;
    fn read(x: &[f32]) -> Self;
    fn write(self, x: &mut [f32]);
    /// `self + a * b`
    fn plus(self, a: Self, b: Self) -> Self;
    fn times(self, a: Self) -> Self;
    fn max(self, a: Self) -> Self;
}
#[derive(Clone, Copy)]
struct Plain([f32; 8]);
impl Eight for Plain {
    #[inline(always)]
    fn all(v: f32) -> Self {
        Self([v; 8])
    }
    #[inline(always)]
    fn read(x: &[f32]) -> Self {
        Self(std::array::from_fn(|i| x[i]))
    }
    #[inline(always)]
    fn write(self, x: &mut [f32]) {
        x[..8].copy_from_slice(&self.0);
    }
    #[inline(always)]
    fn plus(self, a: Self, b: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + a.0[i] * b.0[i]))
    }
    #[inline(always)]
    fn times(self, a: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] * a.0[i]))
    }
    #[inline(always)]
    fn max(self, a: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i].max(a.0[i])))
    }
}
#[cfg(target_arch = "x86_64")]
mod avx {
    use std::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub struct Avx(__m256);
    // SAFETY: only `Memory::fast` uses this type, after asking the processor for
    // AVX2 and FMA. Reads and writes check the length of their slices first.
    impl super::Eight for Avx {
        #[inline(always)]
        fn all(v: f32) -> Self {
            unsafe { Self(_mm256_set1_ps(v)) }
        }
        #[inline(always)]
        fn read(x: &[f32]) -> Self {
            let x = &x[..8];
            unsafe { Self(_mm256_loadu_ps(x.as_ptr())) }
        }
        #[inline(always)]
        fn write(self, x: &mut [f32]) {
            let x = &mut x[..8];
            unsafe { _mm256_storeu_ps(x.as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        fn plus(self, a: Self, b: Self) -> Self {
            unsafe { Self(_mm256_fmadd_ps(a.0, b.0, self.0)) }
        }
        #[inline(always)]
        fn times(self, a: Self) -> Self {
            unsafe { Self(_mm256_mul_ps(self.0, a.0)) }
        }
        #[inline(always)]
        fn max(self, a: Self) -> Self {
            unsafe { Self(_mm256_max_ps(self.0, a.0)) }
        }
    }
}

/// Weights by blocks of answers, ready for `rows`.
struct Dense {
    inputs: usize,
    outputs: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
}
struct Norm {
    gain: Vec<f32>,
    bias: Vec<f32>,
}
struct Layer {
    apart: usize,
    time: Vec<f32>,
    key: Vec<f32>,
    norm: Norm,
    up: Dense,
    down: Dense,
    /// What the strongest key says to all others.
    all: Option<Dense>,
}
pub struct Net {
    first: Dense,
    layers: Vec<Layer>,
    norm: Norm,
    last: Dense,
}

/// The stored half-precision numbers in the order the network was built.
struct Numbers<'a>(&'a [u8]);
impl Numbers<'_> {
    fn some(&mut self, count: usize) -> Vec<f32> {
        let (now, rest) = self.0.split_at(count * 2);
        self.0 = rest;
        now.as_chunks::<2>().0.iter().map(|b| whole(*b)).collect()
    }
    /// Taps first, so all channels of one tap are weighed at once.
    fn turned(&mut self, taps: usize) -> Vec<f32> {
        let w = self.some(WIDE * taps);
        (0..WIDE * taps)
            .map(|i| w[i % WIDE * taps + i / WIDE])
            .collect()
    }
    fn norm(&mut self) -> Norm {
        Norm {
            gain: self.some(WIDE),
            bias: self.some(WIDE),
        }
    }
    fn dense(&mut self, inputs: usize, outputs: usize) -> Dense {
        let w = self.some(inputs * outputs);
        let mut bias = self.some(outputs);
        let wide = outputs.next_multiple_of(LANE);
        bias.resize(wide, 0.);
        let mut weights = vec![0.; wide * inputs];
        for (i, v) in w.iter().enumerate() {
            let (to, from) = (i / inputs, i % inputs);
            weights[(to / LANE * inputs + from) * LANE + to % LANE] = *v;
        }
        Dense {
            inputs,
            outputs: wide,
            weights,
            bias,
        }
    }
}
/// A half-precision number, finite by construction.
fn whole(b: [u8; 2]) -> f32 {
    let v = u32::from(u16::from_le_bytes(b));
    let size = match v >> 10 & 31 {
        0 => (v & 1023) as f32 / (1 << 24) as f32,
        e => f32::from_bits((e + 112) << 23 | (v & 1023) << 13),
    };
    if v >> 15 == 1 { -size } else { size }
}

/// Answers for `R` rows of inputs at once.
#[inline(always)]
fn rows<V: Eight, const R: usize>(d: &Dense, x: &[f32], y: &mut [f32]) {
    let x: [&[f32]; R] = std::array::from_fn(|r| &x[r * d.inputs..][..d.inputs]);
    let blocks = d.weights.chunks_exact(LANE * d.inputs);
    for (block, (w, b)) in blocks.zip(d.bias.as_chunks::<LANE>().0).enumerate() {
        let mut sum = [[V::read(b), V::read(&b[8..])]; R];
        for (k, w) in w.as_chunks::<LANE>().0.iter().enumerate() {
            let w = [V::read(w), V::read(&w[8..])];
            for (sum, x) in sum.iter_mut().zip(&x) {
                // SAFETY: a block holds one lane for each input, as does every row.
                let v = V::all(unsafe { *x.get_unchecked(k) });
                sum[0] = sum[0].plus(w[0], v);
                sum[1] = sum[1].plus(w[1], v);
            }
        }
        for (r, sum) in sum.iter().enumerate() {
            let y = &mut y[r * d.outputs + block * LANE..][..LANE];
            sum[0].write(y);
            sum[1].write(&mut y[8..]);
        }
    }
}
#[inline(always)]
fn dense<V: Eight>(d: &Dense, x: &[f32], y: &mut [f32]) {
    const R: usize = 4;
    let mut x = x.chunks_exact(d.inputs * R);
    let mut y = y.chunks_exact_mut(d.outputs * R);
    for (x, y) in (&mut x).zip(&mut y) {
        rows::<V, R>(d, x, y);
    }
    let (x, y) = (x.remainder(), y.into_remainder());
    for (x, y) in x.chunks_exact(d.inputs).zip(y.chunks_exact_mut(d.outputs)) {
        rows::<V, 1>(d, x, y);
    }
}
/// Adds each row of inputs times its weights into one row of channels.
#[inline(always)]
fn taps<'a, V: Eight>(y: &mut [f32], pairs: impl Iterator<Item = (&'a [f32], &'a [f32])>) {
    let mut sum: [V; WIDE / 8] = std::array::from_fn(|i| V::read(&y[i * 8..]));
    for (x, w) in pairs {
        let (x, w) = (&x[..WIDE], &w[..WIDE]);
        for (i, sum) in sum.iter_mut().enumerate() {
            *sum = sum.plus(V::read(&x[i * 8..]), V::read(&w[i * 8..]));
        }
    }
    for (i, sum) in sum.iter().enumerate() {
        sum.write(&mut y[i * 8..]);
    }
}
impl Norm {
    /// Brings one row of channels to the same size.
    #[inline(always)]
    fn even<V: Eight>(&self, y: &mut [f32]) {
        let mut sum = [V::all(0.); 4];
        for y in y.as_chunks::<32>().0 {
            for (i, sum) in sum.iter_mut().enumerate() {
                let v = V::read(&y[i * 8..]);
                *sum = sum.plus(v, v);
            }
        }
        let mut power = [0f32; 32];
        for (i, sum) in sum.iter().enumerate() {
            sum.write(&mut power[i * 8..]);
        }
        let mean = power.iter().sum::<f32>() / WIDE as f32;
        let scale = V::all(1. / (mean + 1e-4).sqrt());
        let own = self
            .gain
            .as_chunks::<8>()
            .0
            .iter()
            .zip(self.bias.as_chunks::<8>().0);
        for (y, (gain, bias)) in y.as_chunks_mut::<8>().0.iter_mut().zip(own) {
            V::read(bias)
                .plus(V::read(y).times(scale), V::read(gain))
                .write(y);
        }
    }
}

impl Net {
    pub fn get() -> &'static Self {
        static NET: std::sync::LazyLock<Net> =
            std::sync::LazyLock::new(|| Net::load(include_bytes!("../transcribe.bin")));
        &NET
    }
    pub fn guitar() -> &'static Self {
        static NET: std::sync::LazyLock<Net> =
            std::sync::LazyLock::new(|| Net::load(include_bytes!("../guitar.bin")));
        &NET
    }
    fn load(bytes: &[u8]) -> Self {
        let mut n = Numbers(bytes);
        let first = n.dense(CLUES, WIDE);
        let layers = (0..)
            .zip(APART)
            .map(|(i, apart)| Layer {
                apart,
                time: n.turned(TAPS),
                key: n.turned(REACH),
                norm: n.norm(),
                up: n.dense(WIDE, DEEP),
                down: n.dense(DEEP, WIDE),
                all: (i % 2 == 1).then(|| n.dense(WIDE, WIDE)),
            })
            .collect();
        let net = Net {
            first,
            layers,
            norm: n.norm(),
            last: n.dense(WIDE, 3),
        };
        assert!(n.0.is_empty(), "Weights fit another network");
        net
    }
    /// Steps on each side that can change an answer.
    pub fn reach(&self) -> usize {
        self.layers.iter().map(|l| l.apart * (TAPS / 2)).sum()
    }
}

/// The last steps of every layer.
pub struct Memory<'a> {
    net: &'a Net,
    rings: Vec<Vec<f32>>,
    seen: usize,
    at: isize,
    span: std::ops::Range<isize>,
    now: Vec<f32>,
    mixed: Vec<f32>,
    hidden: Vec<f32>,
}
impl<'a> Memory<'a> {
    /// Goes from one step to the end of the recording, with nothing around them.
    pub fn new(net: &'a Net, from: usize, end: usize) -> Self {
        const ROW: usize = KEYS * WIDE;
        Self {
            net,
            rings: net
                .layers
                .iter()
                .map(|l| vec![0.; (l.apart * (TAPS - 1) + 1) * ROW])
                .collect(),
            seen: 0,
            at: from as isize,
            span: from as isize..end as isize,
            now: vec![0.; ROW],
            mixed: vec![0.; ROW],
            hidden: vec![0.; KEYS * DEEP],
        }
    }
    /// Takes the clues of the next step, or none after the end, and answers for
    /// the step `reach` before it: how sure a start is, how sure the key is
    /// sounding, and the attack in steps from this one.
    pub fn step(&mut self, clues: Option<&[f32]>, out: &mut [[f32; 3]; KEYS]) {
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            // SAFETY: the processor has just said it can.
            return unsafe { self.fast(clues, out) };
        }
        self.go::<Plain>(clues, out);
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn fast(&mut self, clues: Option<&[f32]>, out: &mut [[f32; 3]; KEYS]) {
        self.go::<avx::Avx>(clues, out);
    }
    #[inline(always)]
    fn go<V: Eight>(&mut self, clues: Option<&[f32]>, out: &mut [[f32; 3]; KEYS]) {
        const ROW: usize = KEYS * WIDE;
        const HALF: usize = REACH / 2;
        let mut at = self.at;
        self.at += 1;
        match clues {
            Some(x) => dense::<V>(&self.net.first, x, &mut self.now),
            None => self.now.fill(0.),
        }
        for (layer, ring) in self.net.layers.iter().zip(&mut self.rings) {
            let len = layer.apart * (TAPS - 1) + 1;
            let head = self.seen % len;
            ring[head * ROW..][..ROW].copy_from_slice(&self.now);
            // From here on the layer speaks about the step in the middle of its taps.
            at -= (layer.apart * (TAPS / 2)) as isize;
            if !self.span.contains(&at) {
                self.now.fill(0.);
                continue;
            }
            let back: [&[f32]; TAPS] = std::array::from_fn(|t| {
                let ago = (TAPS - 1 - t) * layer.apart;
                &ring[(head + len - ago) % len * ROW..][..ROW]
            });
            let middle = back[TAPS / 2];
            self.mixed.fill(0.);
            for (key, y) in self.mixed.as_chunks_mut::<WIDE>().0.iter_mut().enumerate() {
                let time = back.iter().zip(layer.time.as_chunks::<WIDE>().0);
                taps::<V>(y, time.map(|(x, w)| (&x[key * WIDE..], &w[..])));
                let near = key.saturating_sub(HALF)..(key + HALF + 1).min(KEYS);
                taps::<V>(
                    y,
                    near.map(|k| {
                        let tap = k + HALF - key;
                        (&middle[k * WIDE..], &layer.key[tap * WIDE..])
                    }),
                );
                layer.norm.even::<V>(y);
            }
            dense::<V>(&layer.up, &self.mixed, &mut self.hidden);
            for h in self.hidden.as_chunks_mut::<8>().0 {
                V::read(h).max(V::all(0.)).write(h);
            }
            dense::<V>(&layer.down, &self.hidden, &mut self.now);
            if let Some(all) = &layer.all {
                let mut top = [f32::MIN; WIDE];
                for y in self.mixed.as_chunks::<WIDE>().0 {
                    for (top, y) in top
                        .as_chunks_mut::<8>()
                        .0
                        .iter_mut()
                        .zip(y.as_chunks::<8>().0)
                    {
                        V::read(top).max(V::read(y)).write(top);
                    }
                }
                let mut said = [0.; WIDE];
                dense::<V>(all, &top, &mut said);
                for row in self.now.as_chunks_mut::<WIDE>().0 {
                    row.iter_mut().zip(&said).for_each(|(a, b)| *a += b);
                }
            }
            self.now.iter_mut().zip(middle).for_each(|(a, x)| *a += x);
        }
        self.seen += 1;
        if !self.span.contains(&at) {
            return;
        }
        for row in self.now.as_chunks_mut::<WIDE>().0 {
            self.net.norm.even::<V>(row);
        }
        let mut told = [0.; KEYS * LANE];
        dense::<V>(&self.net.last, &self.now, &mut told);
        for (out, told) in out.iter_mut().zip(told.as_chunks::<LANE>().0) {
            out.copy_from_slice(&told[..3]);
        }
    }
}
