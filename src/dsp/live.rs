//! Spectrum and loudness that keep up with playback. The definitions are those
//! of `analysis::levels`, fed a little at a time.
use super::{analysis::Weighting, *};

const SIZE: usize = 4096;
/// Points of the drawn curve, evenly spaced in pitch from 20 Hz to 20 kHz.
pub const POINTS: usize = 120;
/// Tenths of a second kept for the integrated reading, about two hours.
const LONGEST: usize = 72_000;

pub struct Live {
    rate: u32,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// The newest frames, folded to mono energy only after the transform.
    recent: Vec<Frame>,
    curve: [f32; POINTS],
    meter: Meter,
}
/// Loudness units over the last 0.4 s, the last 3 s and the whole playback.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loudness {
    pub momentary: Option<f32>,
    pub short: Option<f32>,
    pub integrated: Option<f32>,
    pub true_peak: Option<f32>,
}
impl Live {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate.max(1),
            fft: FftPlanner::new().plan_fft_forward(SIZE),
            window: (0..SIZE)
                .map(|i| 0.5 - 0.5 * (2. * PI * i as f32 / SIZE as f32).cos())
                .collect(),
            recent: vec![[0.; 2]; SIZE],
            curve: [-120.; POINTS],
            meter: Meter::new(rate),
        }
    }
    pub fn hear(&mut self, frames: &[Frame]) {
        if frames.is_empty() {
            return;
        }
        self.meter.hear(frames);
        self.recent.extend_from_slice(frames);
        self.recent.drain(..self.recent.len() - SIZE);
        self.transform(frames.len() as f32 / self.rate as f32);
    }
    fn transform(&mut self, elapsed: f32) {
        // One transform carries left and right as real and imaginary parts.
        let mut z: Vec<_> = self
            .recent
            .iter()
            .zip(&self.window)
            .map(|(f, w)| C::new(f[0] * w, f[1] * w))
            .collect();
        self.fft.process(&mut z);
        // Both channels at full scale read 0 dB on a steady tone.
        let power: Vec<_> = (0..=SIZE / 2)
            .map(|k| (z[k].norm_sqr() + z[(SIZE - k) % SIZE].norm_sqr()) * 0.5)
            .map(|p| p * 0.5 * (4. / SIZE as f32).powi(2))
            .collect();
        let bin = |i: f32| {
            let hz = 20. * 1000f32.powf(i / (POINTS - 1) as f32);
            hz * SIZE as f32 / self.rate as f32
        };
        let fall = 36. * elapsed;
        for (i, out) in self.curve.iter_mut().enumerate() {
            let (a, b) = (bin(i as f32 - 0.5), bin(i as f32 + 0.5));
            let last = power.len() - 1;
            let p = if b - a < 1. {
                // Low notes fall between bins. Blend the two neighbors.
                let at = ((a + b) * 0.5).min(last as f32);
                let k = at as usize;
                power[k] + (power[(k + 1).min(last)] - power[k]) * at.fract()
            } else {
                let from = (a.ceil() as usize).min(last);
                let to = (b.ceil() as usize).clamp(from + 1, power.len());
                power[from..to].iter().copied().fold(0., f32::max)
            };
            let now = 10. * p.max(1e-12).log10();
            *out = now.max(*out - fall);
        }
    }
    /// Level in dB at each point, falling back slowly after a peak.
    pub fn curve(&self) -> &[f32; POINTS] {
        &self.curve
    }
    pub fn loudness(&self) -> Loudness {
        self.meter.loudness()
    }
}

/// Streaming loudness and true peak without the spectrum transform.
pub(crate) struct Meter {
    rate: u32,
    weighting: Weighting,
    sum: f32,
    count: usize,
    /// Mean square of each tenth of a second.
    tenths: Vec<f32>,
    tail: Vec<Frame>,
    peak: f32,
}
impl Meter {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            weighting: Weighting::new(rate),
            sum: 0.,
            count: 0,
            tenths: vec![],
            tail: vec![[0.; 2]; 23],
            peak: 0.,
        }
    }
    pub fn hear(&mut self, frames: &[Frame]) {
        let hop = (self.rate as usize / 10).max(1);
        for &f in frames {
            let [a, b] = self.weighting.run(f);
            self.sum += a * a + b * b;
            self.count += 1;
            if self.count == hop {
                if self.tenths.len() < LONGEST {
                    self.tenths.push(self.sum / hop as f32);
                }
                (self.sum, self.count) = (0., 0);
            }
        }
        self.tail.extend_from_slice(frames);
        self.peak = analysis::true_peak(&self.tail, self.peak);
        self.tail.drain(..self.tail.len() - 23);
    }
    pub fn finish(mut self) -> Loudness {
        if self.count > 0 {
            self.tenths.push(self.sum / self.count as f32);
        }
        self.tail.extend([[0.; 2]; 12]);
        self.peak = analysis::true_peak(&self.tail, self.peak);
        self.loudness()
    }
    pub fn loudness(&self) -> Loudness {
        let last = |n: usize| {
            let from = self.tenths.len().checked_sub(n)?;
            let mean = self.tenths[from..].iter().sum::<f32>() / n as f32;
            (mean > 1e-9).then(|| analysis::units(mean))
        };
        Loudness {
            momentary: last(4),
            short: last(30),
            integrated: analysis::gated(&self.tenths),
            true_peak: (self.peak > 0.).then(|| 20. * self.peak.log10()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(hz: f32, gain: f32, seconds: f32) -> Vec<Frame> {
        (0..(seconds * 48_000.) as usize)
            .map(|i| [gain * (2. * PI * hz * i as f32 / 48_000.).sin(); 2])
            .collect()
    }
    #[test]
    fn live_loudness_agrees_with_the_offline_measurement() {
        let mut song = tone(440., 0.4, 4.);
        song.extend(tone(1000., 0.1, 4.));
        song.extend(vec![[0.; 2]; 48_000]);
        let offline = analysis::levels(&song, 48_000);
        let mut live = Live::new(48_000);
        for part in song.chunks(737) {
            live.hear(part);
        }
        let l = live.loudness();
        assert!((l.integrated.unwrap() - offline.lufs.unwrap()).abs() < 0.05);
        assert!((l.true_peak.unwrap() - offline.true_peak_dbfs.unwrap()).abs() < 0.01);
        assert_eq!(l.momentary, None, "silence has no loudness");
    }
    #[test]
    fn a_tone_stands_at_its_own_pitch_and_level() {
        let mut live = Live::new(48_000);
        live.hear(&tone(1000., 0.5, 0.3));
        let curve = live.curve();
        let top = (0..POINTS)
            .max_by(|&a, &b| curve[a].total_cmp(&curve[b]))
            .unwrap();
        let hz = 20. * 1000f32.powf(top as f32 / (POINTS - 1) as f32);
        assert!((hz / 1000.).log2().abs() < 0.06, "{hz}");
        assert!((curve[top] + 6.).abs() < 1.5, "{}", curve[top]);
        assert!(curve[POINTS - 1] < -60.);
    }
}
