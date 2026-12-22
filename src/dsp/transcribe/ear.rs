//! What a recording looks like to the network: four spectra read at even steps
//! of pitch.
use super::*;

/// The lowest key and how many there are, as on a piano.
pub const LOW: usize = 21;
pub const KEYS: usize = 88;
/// Rows in a semitone.
const PER: usize = 3;
/// Rows begin this many semitones below the lowest key.
const UNDER: usize = 26;
pub const ROWS: usize = (UNDER + KEYS + 45) * PER;
/// Window lengths in seconds.
const WINDOWS: [f32; 4] = [0.512, 0.256, 0.128, 0.032];
/// Overtones above this cannot change a note.
const CEILING: f32 = 7840.;
/// Semitones from a key to its overtones and to the keys it is mistaken for.
const OVER: [isize; 16] = [
    -24, -19, -12, -7, 0, 12, 19, 24, 28, 31, 34, 36, 38, 40, 42, 43,
];
pub const CLUES: usize = 4 * OVER.len() * PER + 2;

/// Heights in powers of ten for each window.
pub type Look = [[f32; ROWS]; 4];
struct Lens {
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    /// The first bin of each row and the weights from there.
    rows: Vec<(usize, Vec<f32>)>,
}
pub struct Desk {
    wave: Vec<C>,
    scratch: Vec<C>,
}
pub struct Ear {
    lens: Vec<Lens>,
    rate: f32,
}

/// The closest even length made of small factors, which transforms fastest.
fn smooth(n: f32) -> usize {
    let fits = |mut n: usize| {
        for p in [2, 3, 5] {
            while n.is_multiple_of(p) {
                n /= p;
            }
        }
        n == 1
    };
    let half = (n / 2.).round().max(1.) as usize;
    (half..).find(|n| fits(*n)).unwrap_or(half) * 2
}
fn hertz(row: f32) -> f32 {
    440. * 2f32.powf((LOW as f32 - UNDER as f32 + (row - 1.) / PER as f32 - 69.) / 12.)
}

impl Ear {
    pub fn new(rate: u32) -> Self {
        let rate = rate as f32;
        let mut plan = FftPlanner::new();
        let lens = WINDOWS
            .iter()
            .map(|seconds| {
                let n = smooth(seconds * rate);
                let window = (0..n)
                    .map(|i| (1. - (TAU * i as f32 / n as f32).cos()) / n as f32)
                    .collect();
                let rows = (0..ROWS)
                    .map(|row| {
                        let hz = hertz(row as f32);
                        if hz > CEILING.min(rate * 0.49) {
                            return (0, vec![]);
                        }
                        let centre = hz * n as f32 / rate;
                        let half = (centre * (2f32.powf(1. / (12 * PER) as f32) - 1.)).max(1.);
                        let from = ((centre - half).floor() as usize + 1).max(1);
                        let to = ((centre + half).ceil() as usize).min(n / 2);
                        let mut w: Vec<_> = (from..to)
                            .map(|bin| 1. - (bin as f32 - centre).abs() / half)
                            .collect();
                        let sum = w.iter().sum::<f32>().max(1.);
                        w.iter_mut().for_each(|v| *v /= sum);
                        (from, w)
                    })
                    .collect();
                Lens {
                    window,
                    fft: plan.plan_fft_forward(n),
                    rows,
                }
            })
            .collect();
        Self { lens, rate }
    }
    pub fn desk(&self) -> Desk {
        let most = |size: fn(&Lens) -> usize| self.lens.iter().map(size).max().unwrap_or(0);
        Desk {
            wave: vec![C::default(); most(|l| l.window.len())],
            scratch: vec![C::default(); most(|l| l.fft.get_inplace_scratch_len())],
        }
    }
    pub fn steps(&self, samples: usize) -> usize {
        (samples as f64 / f64::from(self.rate) * f64::from(PACE)) as usize
    }
    /// Reads both moments with one transform and gives the height at each row.
    fn read(
        &self,
        lens: &Lens,
        sound: &[f32],
        steps: [usize; 2],
        desk: &mut Desk,
        mut put: impl FnMut(usize, usize, f32),
    ) {
        let n = lens.window.len();
        let wave = &mut desk.wave[..n];
        let from = steps.map(|s| {
            (s as f64 * f64::from(self.rate) / f64::from(PACE)).round() as isize - n as isize / 2
        });
        let at = |i: isize| {
            usize::try_from(i)
                .ok()
                .and_then(|i| sound.get(i))
                .copied()
                .unwrap_or(0.)
        };
        for (i, (z, w)) in wave.iter_mut().zip(&lens.window).enumerate() {
            let i = i as isize;
            *z = C::new(at(from[0] + i) * w, at(from[1] + i) * w);
        }
        lens.fft.process_with_scratch(wave, &mut desk.scratch);
        for (row, (first, weights)) in lens.rows.iter().enumerate() {
            let (mut p, mut q) = (0., 0.);
            for (k, w) in weights.iter().enumerate() {
                // Two real signals share one transform and part by symmetry.
                let (a, b) = (wave[first + k], wave[n - first - k].conj());
                p += w * (a + b).norm();
                q += w * (a - b).norm();
            }
            put(0, row, p * 0.5);
            put(1, row, q * 0.5);
        }
    }
    pub fn look(&self, sound: &[f32], steps: [usize; 2], desk: &mut Desk, out: &mut [Look; 2]) {
        for (i, lens) in self.lens.iter().enumerate() {
            self.read(lens, sound, steps, desk, |s, row, v| {
                out[s][i][row] = (v + 1e-6).log10();
            });
        }
    }
    /// How high the loud moments reach. Everything is measured against it.
    pub fn loud(&self, sound: &[f32], cancel: Cancel) -> Option<f32> {
        const EVERY: usize = 7;
        let pairs = self.steps(sound.len()).div_ceil(EVERY * 2);
        let mut tops: Vec<f32> = super::steps(pairs, cancel, |range| {
            let mut desk = self.desk();
            range
                .map(|i| {
                    let mut top = [0f32; 2];
                    let at = [i * 2 * EVERY, (i * 2 + 1) * EVERY];
                    self.read(&self.lens[1], sound, at, &mut desk, |s, _, v| {
                        top[s] = top[s].max(v);
                    });
                    top
                })
                .collect()
        })?
        .into_iter()
        .flatten()
        .map(|v| (v + 1e-6).log10())
        .collect();
        tops.sort_by(f32::total_cmp);
        Some(tops.get(tops.len() * 19 / 20).copied().unwrap_or(0.))
    }
    /// How strongly a key sounds just after its attack.
    pub fn level(&self, sound: &[f32], start: f32, pitch: u8, desk: &mut Desk) -> f32 {
        let step = (start * PACE).round() as usize;
        let key = (UNDER + usize::from(pitch) - LOW) * PER + 1;
        let own = [0, 12, 19].map(|over| key + over * PER);
        let mut power = [0f32; 2];
        self.read(
            &self.lens[2],
            sound,
            [step + 4, step + 9],
            desk,
            |s, row, v| {
                if own.contains(&row) {
                    power[s] += v * v;
                }
            },
        );
        power[0].max(power[1]).sqrt()
    }
}

/// What a look says about each key, lowest key first.
pub fn clues(look: &Look, loud: f32, out: &mut [f32]) {
    let mut flat = [[0f32; ROWS]; 4];
    for (flat, look) in flat.iter_mut().zip(look) {
        for (f, l) in flat.iter_mut().zip(look) {
            *f = (l - loud).max(-5.) + 2.5;
        }
    }
    for (key, out) in out.as_chunks_mut::<CLUES>().0.iter_mut().enumerate() {
        let (body, place) = out.split_at_mut(CLUES - 2);
        for (out, f) in body
            .as_chunks_mut::<{ OVER.len() * PER }>()
            .0
            .iter_mut()
            .zip(&flat)
        {
            for (out, over) in out.as_chunks_mut::<PER>().0.iter_mut().zip(OVER) {
                let row = (UNDER + key).wrapping_add_signed(over) * PER;
                out.copy_from_slice(&f[row..row + PER]);
            }
        }
        let k = key as f32 / 44. - 1.;
        place.copy_from_slice(&[k, k * k]);
    }
}
