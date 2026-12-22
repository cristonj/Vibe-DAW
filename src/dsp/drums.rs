//! Written hits from a drum recording.
use super::{
    transcribe::{Heard, hann, quick_ln, steps},
    *,
};
use crate::parallel;

/// Edges in hertz of the bands a hit is measured in.
const EDGES: [f32; BANDS + 1] = [
    35., 80., 125., 175., 235., 310., 400., 520., 670., 860., 1100., 1400., 1800., 2300., 2900.,
    3700., 4700., 5800., 7000., 8400., 10000., 12000., 14500., 17500., 21000.,
];
const BANDS: usize = 24;
/// Steps after an attack that are measured together, a little before to long after.
const TIMES: [(isize, isize); 14] = [
    (-5, -3),
    (-2, -2),
    (-1, -1),
    (0, 0),
    (1, 1),
    (2, 2),
    (3, 3),
    (4, 5),
    (6, 7),
    (8, 10),
    (11, 14),
    (15, 19),
    (20, 26),
    (27, 36),
];
/// Narrow bands where kicks and toms have their pitch.
const DEEP: usize = 14;
const DEEP_LOW: f32 = 32.;
const DEEP_HIGH: f32 = 520.;
type Row = [f32; BANDS];
pub const CLUES: usize = BANDS * (TIMES.len() + 1) + DEEP * 2 + 6;
pub type Clues = [f32; CLUES];

/// Sums of a power spectrum between edges, sharing a bin that an edge splits.
struct Bands(Vec<(usize, Vec<f32>)>);
impl Bands {
    fn new(edges: &[f32], width: f32, bins: usize) -> Self {
        Self(
            edges
                .windows(2)
                .map(|e| {
                    // Bin k covers half a bin to either side of its centre.
                    let (a, b) = (e[0] / width + 0.5, e[1] / width + 0.5);
                    let first = (a as usize).min(bins - 1);
                    let last = (b as usize).min(bins - 1);
                    let part = (first..=last)
                        .map(|k| (b.min(k as f32 + 1.) - a.max(k as f32)).max(0.))
                        .collect();
                    (first, part)
                })
                .collect(),
        )
    }
    fn read(&self, power: &[f32], out: &mut [f32]) {
        for (v, (first, part)) in out.iter_mut().zip(&self.0) {
            *v = part.iter().zip(&power[*first..]).map(|(w, p)| w * p).sum();
        }
    }
}

/// Two real windows of a recording through one transform.
struct Lens {
    n: usize,
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
}
struct Desk {
    z: Vec<C>,
    scratch: Vec<C>,
    power: [Vec<f32>; 2],
}
impl Lens {
    fn new(n: usize) -> Self {
        let mut window = hann(n);
        // A sine of height one gives a peak of one.
        let gain = 1. / n as f32;
        window.iter_mut().for_each(|w| *w *= gain);
        Self {
            n,
            window,
            fft: FftPlanner::new().plan_fft_forward(n),
        }
    }
    fn desk(&self) -> Desk {
        Desk {
            z: vec![C::default(); self.n],
            scratch: vec![C::default(); self.fft.get_inplace_scratch_len()],
            power: std::array::from_fn(|_| vec![0.; self.n / 2]),
        }
    }
    /// Power spectra of the windows that start at `from`, silent past the ends.
    fn read(&self, frames: &[Frame], from: [isize; 2], desk: &mut Desk) {
        let n = self.n;
        let slice = |a: isize| {
            (a >= 0 && a as usize + n <= frames.len()).then(|| &frames[a as usize..][..n])
        };
        if let (Some(a), Some(b)) = (slice(from[0]), slice(from[1])) {
            for (((z, w), a), b) in desk.z.iter_mut().zip(&self.window).zip(a).zip(b) {
                *z = C::new((a[0] + a[1]) * w, (b[0] + b[1]) * w);
            }
        } else {
            let at = |i: isize| {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| frames.get(i))
                    .map_or(0., |f| f[0] + f[1])
            };
            for (i, (z, w)) in desk.z.iter_mut().zip(&self.window).enumerate() {
                *z = C::new(at(from[0] + i as isize) * w, at(from[1] + i as isize) * w);
            }
        }
        self.fft
            .process_with_scratch(&mut desk.z, &mut desk.scratch);
        let [left, right] = &mut desk.power;
        let pairs = desk.z[1..n / 2]
            .iter()
            .zip(desk.z[n / 2 + 1..].iter().rev());
        for ((l, r), (a, b)) in left[1..].iter_mut().zip(&mut right[1..]).zip(pairs) {
            let (p, q) = (a.re + b.re, a.im - b.im);
            let (s, t) = (a.im + b.im, a.re - b.re);
            *l = p * p + q * q;
            *r = s * s + t * t;
        }
    }
}

pub struct Sound {
    hop: f32,
    /// Power of the loudest moments, one everywhere else.
    loud: f32,
    /// Power in each band at every step, against the loudest of the recording.
    rows: Vec<Row>,
    /// How loud each band gets.
    tops: Row,
    /// New sound at each step: everywhere, low, and high.
    pub rise: Vec<[f32; 3]>,
}

impl Sound {
    pub fn new(frames: &[Frame], rate: u32, cancel: Cancel) -> Option<Self> {
        let n = ((rate as f32 * 0.018) as usize).next_power_of_two().max(64);
        let lens = Lens::new(n);
        let bands = Bands::new(&EDGES, rate as f32 / n as f32, n / 2);
        let hop = rate as f32 / 100.;
        let count = (frames.len() as f32 / hop).ceil() as usize;
        let mut rows: Vec<Row> = steps(count.div_ceil(2), cancel, |range| {
            let mut desk = lens.desk();
            range
                .map(|i| {
                    let from =
                        [i * 2, i * 2 + 1].map(|s| (s as f32 * hop) as isize - n as isize / 2);
                    lens.read(frames, from, &mut desk);
                    let mut pair = [[0f32; BANDS]; 2];
                    for (row, power) in pair.iter_mut().zip(&desk.power) {
                        bands.read(power, row);
                    }
                    pair
                })
                .collect()
        })?
        .concat();
        rows.truncate(count);
        // The loudest moments set the scale, but one click does not.
        let mut sums: Vec<f32> = rows.iter().map(|r| r.iter().sum()).collect();
        let high = |v: &mut Vec<f32>| {
            if v.is_empty() {
                return 0.;
            }
            let i = (v.len() - 1) * 98 / 100;
            *v.select_nth_unstable_by(i, f32::total_cmp).1
        };
        let loud = high(&mut sums).max(1e-10);
        for v in rows.iter_mut().flatten() {
            *v /= loud;
        }
        let tops = std::array::from_fn(|b| {
            let mut v: Vec<f32> = rows.iter().map(|r| r[b]).collect();
            high(&mut v)
        });
        let bend: Vec<Row> = rows
            .iter()
            .map(|r| std::array::from_fn(|b| quick_ln(1. + r[b] * 1000. / tops[b].max(1e-5))))
            .collect();
        let rise = (0..count)
            .map(|t| {
                if t < 2 {
                    let sum = |a: &[f32]| a.iter().sum::<f32>() / a.len() as f32;
                    return if t == 0 {
                        [sum(&bend[0]), sum(&bend[0][..4]), sum(&bend[0][15..])]
                    } else {
                        [0.; 3]
                    };
                }
                let (now, a, b) = (&bend[t], &bend[t - 2], &bend[t.max(3) - 3]);
                let up = |r: std::ops::Range<usize>| {
                    let n = r.len() as f32;
                    r.map(|k| (now[k] - a[k].max(b[k])).max(0.)).sum::<f32>() / n
                };
                [up(0..BANDS), up(0..4), up(15..BANDS)]
            })
            .collect();
        Some(Self {
            hop,
            loud,
            rows,
            tops,
            rise,
        })
    }
    /// Steps where something may have been hit. Far too many on purpose: what is
    /// passed over here is lost, and the judge turns down the rest.
    pub fn attacks(&self) -> Vec<usize> {
        const LEAST: [f32; 3] = [0.03, 0.06, 0.06];
        let n = self.rise.len();
        let mut out: Vec<usize> = vec![];
        for i in 0..n {
            let hit = (0..3).any(|k| {
                let v = self.rise[i][k];
                let near = &self.rise[i.saturating_sub(2)..(i + 3).min(n)];
                let around = &self.rise[i.saturating_sub(10)..(i + 11).min(n)];
                let mean = around.iter().map(|r| r[k]).sum::<f32>() / around.len() as f32;
                v > LEAST[k] + mean * 0.1 && near.iter().all(|r| r[k] <= v)
            });
            if !hit {
                continue;
            }
            match out.last_mut() {
                // Bands that peak a step apart belong to one hit.
                Some(last) if i - *last < 3 => {
                    if self.rise[i][0] > self.rise[*last][0] {
                        *last = i;
                    }
                }
                _ => out.push(i),
            }
        }
        out
    }
    /// When the sound near a step really starts, to half a thousandth of a second.
    pub fn moment(&self, frames: &[Frame], rate: u32, step: usize) -> f32 {
        const BACK: usize = 60;
        const COUNT: usize = 110;
        const SPAN: usize = 8;
        let block = rate as f32 / 2000.;
        let first = step as f32 * self.hop - BACK as f32 * block;
        let at = |i: isize| {
            usize::try_from(i)
                .ok()
                .and_then(|i| frames.get(i))
                .map_or(0., |f| f[0] + f[1])
        };
        // Loudness of the sound and of its fast changes, summed as it goes.
        let mut sums = [[0f32; COUNT + 1]; 2];
        let mut old = at(first as isize - 1);
        for k in 0..COUNT {
            let from = (first + k as f32 * block) as isize;
            let to = (first + (k + 1) as f32 * block) as isize;
            let mut all = [0f32; 2];
            for i in from..to {
                let v = at(i);
                all[0] += v * v;
                all[1] += (v - old) * (v - old);
                old = v;
            }
            for side in 0..2 {
                sums[side][k + 1] = sums[side][k] + all[side];
            }
        }
        let mut best = (f32::MIN, BACK);
        for k in SPAN..COUNT - SPAN {
            let gain = |s: &[f32; COUNT + 1]| {
                let tiny = s[COUNT] * 1e-4 + 1e-12;
                ((s[k + SPAN] - s[k] + tiny) / (s[k] - s[k - SPAN] + tiny)).ln()
            };
            // Nearer the step is likelier when several hits crowd together.
            let away = (k as f32 - BACK as f32) / 40.;
            let v = gain(&sums[0]) + gain(&sums[1]) - away * away;
            if v > best.0 {
                best = (v, k);
            }
        }
        ((first + best.1 as f32 * block) / rate as f32).max(0.)
    }
    /// Loudness of the sound just after a step, 0 to 1 against the loudest hits.
    fn level(&self, step: usize) -> f32 {
        let rows = &self.rows[step..(step + 4).min(self.rows.len())];
        let power = rows.iter().map(|r| r.iter().sum()).fold(0., f32::max);
        power.sqrt().clamp(0.01, 1.)
    }
    pub fn clues(
        &self,
        frames: &[Frame],
        rate: u32,
        attacks: &[usize],
        cancel: Cancel,
    ) -> Option<Vec<Clues>> {
        let n = ((rate as f32 * 0.075) as usize)
            .next_power_of_two()
            .max(256);
        let lens = Lens::new(n);
        let edges: Vec<f32> = (0..=DEEP)
            .map(|i| DEEP_LOW * (DEEP_HIGH / DEEP_LOW).powf(i as f32 / DEEP as f32))
            .collect();
        let bands = Bands::new(&edges, rate as f32 / n as f32, n / 2);
        let last = self.rows.len() - 1;
        let log = |v: f32| quick_ln(v + 1e-8) * 0.2;
        let total: f32 = self.tops.iter().sum::<f32>().max(1e-9);
        steps(attacks.len(), cancel, |range| {
            let mut desk = lens.desk();
            range
                .map(|i| {
                    let step = attacks[i];
                    let mut out = [0f32; CLUES];
                    let mut put = 0;
                    let mut push = |v: f32| {
                        out[put] = v;
                        put += 1;
                    };
                    let row = |away: isize| &self.rows[step.saturating_add_signed(away).min(last)];
                    for (b, top) in self.tops.iter().enumerate() {
                        for (from, to) in TIMES {
                            let sum = (from..=to).map(|k| row(k)[b]).sum::<f32>();
                            push(log(sum / (to - from + 1) as f32));
                        }
                        push(log(top / total));
                    }
                    let at = (step as f32 * self.hop) as isize;
                    let lead = (rate as f32 * 0.012) as isize;
                    lens.read(frames, [at - lead, at - lead - n as isize], &mut desk);
                    for power in &desk.power {
                        let mut deep = [0f32; DEEP];
                        bands.read(power, &mut deep);
                        for v in deep {
                            push(log(v / self.loud));
                        }
                    }
                    let gap = |a: Option<&usize>| {
                        let gap = a.map_or(60., |a| a.abs_diff(step).min(60) as f32);
                        (gap / 10.).ln()
                    };
                    push(gap(i.checked_sub(1).and_then(|i| attacks.get(i))));
                    push(gap(attacks.get(i + 1)));
                    let rise = self.rise[step];
                    for v in rise {
                        push(v * 0.5);
                    }
                    let around = &self.rise[step.saturating_sub(10)..(step + 11).min(last + 1)];
                    let mean = around.iter().map(|r| r[0]).sum::<f32>() / around.len() as f32;
                    push(rise[0] / (mean + 0.1) * 0.2);
                    out
                })
                .collect()
        })
    }
}

/// Drums by their numbers in MIDI, in the order the judge tells them apart.
const DRUMS: [u8; 9] = [36, 38, 42, 46, 48, 45, 43, 49, 51];
const SEEN: usize = 96;
const KEPT: usize = 48;
/// Two strikes of one drum are never closer than this many seconds.
const APART: f32 = 0.05;

/// A bend between -1 and 1 the processor can do side by side, right within 0.0001.
fn bend(x: f32) -> f32 {
    let x = x.clamp(-4.9, 4.9);
    let q = x * x;
    x * (135_135. + q * (17_325. + q * (378. + q)))
        / (135_135. + q * (62_370. + q * (3_150. + q * 28.)))
}
fn gate(x: f32) -> f32 {
    0.5 + 0.5 * bend(x * 0.5)
}

/// One layer: a row of weights for each input, then what is added to each sum.
struct Layer<const N: usize> {
    rows: &'static [[f32; N]],
    bias: [f32; N],
}
struct Numbers(&'static [f32]);
impl Numbers {
    fn take(&mut self, n: usize) -> &'static [f32] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    fn some<const N: usize>(&mut self) -> [f32; N] {
        self.take(N).try_into().unwrap()
    }
    fn layer<const N: usize>(&mut self, inputs: usize) -> Layer<N> {
        Layer {
            rows: self.take(inputs * N).as_chunks().0,
            bias: self.some(),
        }
    }
}
impl<const N: usize> Layer<N> {
    fn add(&self, input: impl Iterator<Item = f32>, sums: &mut [f32; N]) {
        for (v, row) in input.zip(self.rows) {
            for i in 0..N {
                sums[i] += v * row[i];
            }
        }
    }
    fn weigh(&self, input: impl Iterator<Item = f32>) -> [f32; N] {
        let mut sums = self.bias;
        self.add(input, &mut sums);
        sums
    }
}

/// What was heard so far, carried from hit to hit.
struct Memory {
    /// How much of the past to forget, how much of the new to let in, and the new.
    see: [Layer<KEPT>; 3],
    recall: [Layer<KEPT>; 3],
}
impl Memory {
    fn read(numbers: &mut Numbers) -> Self {
        Self {
            see: std::array::from_fn(|_| numbers.layer(SEEN)),
            recall: std::array::from_fn(|_| numbers.layer(KEPT)),
        }
    }
    fn follow<'a>(&self, hits: impl Iterator<Item = &'a [f32; SEEN]>) -> Vec<[f32; KEPT]> {
        let mut now = [0f32; KEPT];
        hits.map(|hit| {
            let [reset, update, new] =
                std::array::from_fn(|k| self.see[k].weigh(hit.iter().copied()));
            let [old_reset, old_update, old] =
                std::array::from_fn(|k| self.recall[k].weigh(now.iter().copied()));
            for i in 0..KEPT {
                let keep = gate(update[i] + old_update[i]);
                let fresh = bend(new[i] + gate(reset[i] + old_reset[i]) * old[i]);
                now[i] = (1. - keep) * fresh + keep * now[i];
            }
            now
        })
        .collect()
    }
}

/// Tells the drums of every attack from its measurements and the hits around it.
struct Judge {
    mean: [f32; CLUES],
    unit: [f32; CLUES],
    see: Layer<SEEN>,
    /// The hits before, and the hits after.
    around: [Memory; 2],
    weigh: Layer<SEEN>,
    tell: Layer<9>,
    /// How sure each drum has to be.
    bars: [f32; 9],
}
impl Judge {
    fn get() -> &'static Self {
        static JUDGE: std::sync::LazyLock<Judge> = std::sync::LazyLock::new(|| {
            let numbers: Vec<f32> = include_bytes!("drums.bin")
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            let mut numbers = Numbers(Vec::leak(numbers));
            Judge {
                mean: numbers.some(),
                unit: numbers.some(),
                see: numbers.layer(CLUES),
                around: std::array::from_fn(|_| Memory::read(&mut numbers)),
                weigh: numbers.layer(SEEN + KEPT * 2),
                tell: numbers.layer(SEEN),
                bars: numbers.some(),
            }
        });
        &JUDGE
    }
    /// How far each drum is above its bar at each attack.
    fn tell(&self, clues: &[Clues], cancel: Cancel) -> Option<Vec<[f32; 9]>> {
        let seen = steps(clues.len(), cancel, |range| {
            clues[range]
                .iter()
                .map(|c| {
                    let even = c.iter().zip(&self.mean).zip(&self.unit);
                    self.see
                        .weigh(even.map(|((v, m), u)| (v - m) * u))
                        .map(bend)
                })
                .collect()
        })?;
        let mut around = parallel::map(vec![false, true], |back| {
            if back {
                let mut after = self.around[1].follow(seen.iter().rev());
                after.reverse();
                after
            } else {
                self.around[0].follow(seen.iter())
            }
        });
        let (after, before) = (around.pop()?, around.pop()?);
        steps(clues.len(), cancel, |range| {
            range
                .map(|i| {
                    let all = seen[i].iter().chain(&before[i]).chain(&after[i]);
                    let weighed = self.weigh.weigh(all.copied()).map(bend);
                    let mut sure = self.tell.weigh(weighed.into_iter());
                    sure.iter_mut().zip(&self.bars).for_each(|(s, b)| *s -= b);
                    sure
                })
                .collect()
        })
    }
}

/// Hits in order, `pitch` being the drum's number in MIDI. Empty when nothing
/// was clearly a drum, None when cancelled.
pub fn drums(frames: &[Frame], rate: u32, cancel: Cancel) -> Option<Vec<Heard>> {
    if rate == 0 || frames.is_empty() {
        return Some(vec![]);
    }
    let sound = Sound::new(frames, rate, cancel)?;
    let attacks = sound.attacks();
    let told = Judge::get().tell(&sound.clues(frames, rate, &attacks, cancel)?, cancel)?;
    let starts = steps(attacks.len(), cancel, |range| {
        range
            .map(|i| sound.moment(frames, rate, attacks[i]))
            .collect()
    })?;
    let mut out: Vec<(f32, Heard)> = vec![];
    for (drum, pitch) in DRUMS.into_iter().enumerate() {
        let from = out.len();
        for ((sure, &start), &step) in told.iter().zip(&starts).zip(&attacks) {
            let sure = sure[drum];
            if sure <= 0. {
                continue;
            }
            if out.len() > from
                && let Some(last) = out.last_mut()
                && start - last.1.start < APART
            {
                if last.0 >= sure {
                    continue;
                }
                out.pop();
            }
            let hit = Heard {
                start,
                end: start + APART,
                pitch,
                level: sound.level(step),
            };
            out.push((sure, hit));
        }
    }
    let mut out: Vec<_> = out.into_iter().map(|h| h.1).collect();
    out.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    Some(out)
}
