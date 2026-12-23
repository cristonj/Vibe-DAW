use super::*;
use crate::dsp::sinc::{BEFORE, Kernel, TAPS};
/// Samples used after the one at the position.
const AFTER: usize = TAPS - BEFORE;
impl Recording {
    pub fn new(sample: Arc<Sample>, c: &Clip) -> Self {
        Self::prepared(
            crate::dsp::stretch::prepared(&sample, c, &Clock::new(120., &[])),
            c,
        )
    }
    pub(crate) fn prepared(data: crate::dsp::stretch::Prepared, c: &Clip) -> Self {
        let count = data.sample.frames.len();
        Self::with_length(data, c, count)
    }
    pub(super) fn with_length(data: crate::dsp::stretch::Prepared, c: &Clip, count: usize) -> Self {
        let sample = data.sample;
        let rate = sample.rate as f64;

        let looped = data
            .looped
            .map(|(a, b, x)| (a * rate, (b * rate).min(count as f64), x * rate));
        Self {
            windows: None,
            sample,
            rate: rate * 2f64.powf(c.semitones as f64 / 12.),
            offset: data.offset * rate,
            gain: db(c.gain_db),
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            reverse: c.reverse && !data.reversed,
            equal: false,
            raw: false,
            looped,
            repeat: c.repeat,
            kernel: Kernel::get(1.),
            ratio: 1.,
        }
        .tuned(EXPORT_RATE)
    }
    fn tuned(mut self, output: u32) -> Self {
        self.tune(output, 1.);
        self
    }
    /// Get ready to play at an output rate, bent up by at most `bend`.
    pub(super) fn tune(&mut self, output: u32, bend: f64) {
        self.ratio = self.rate / output as f64;
        self.kernel = Kernel::get(self.ratio * bend);
        if bend > 1. {
            // Never mistaken for a plain copy.
            self.ratio *= bend;
        }
    }
    fn count(&self) -> usize {
        self.windows
            .as_ref()
            .map_or(self.sample.frames.len(), |w| w.count)
    }
    pub(super) fn position(&self, time: f64) -> f64 {
        let pos = self.offset + time * self.rate;
        if self.repeat {
            if let Some((a, b, x)) = self.looped
                && b > a
            {
                let first = a + x.min((b - a) * 0.5);
                if pos >= b {
                    first + (pos - b) % (b - first)
                } else {
                    pos
                }
            } else {
                pos % self.count() as f64
            }
        } else {
            pos
        }
    }
    /// The recorded frames heard from `from` to `to`, in clip seconds.
    pub(super) fn heard(&self, from: f64, to: f64) -> Vec<std::ops::Range<usize>> {
        let count = self.count();
        let (lo, end, fade) = self
            .looped
            .filter(|&(a, b, _)| self.repeat && b > a)
            .map_or((0., count as f64, 0.), |(a, b, x)| {
                (a, b, x.min((b - a) * 0.5))
            });
        let mut parts = vec![];
        let mut add = |start: f64, stop: f64| {
            // Reads use samples around each position and the loop's crossfade head.
            let mut around = |a: f64, b: f64| {
                let first = (a as usize).saturating_sub(BEFORE + 1);
                parts.push(first..(b as usize + AFTER + 2).min(count));
            };
            around(start, stop);
            if fade > 0. && stop > end - fade {
                around(lo + (start - end + fade).max(0.), lo + stop - end + fade);
            }
            // Without a crossfade they reach across the seam.
            if self.repeat && fade <= 0. {
                let near = TAPS as f64;
                if stop > end - near {
                    around(lo, lo);
                }
                if start < lo + near {
                    around(end - 1., end);
                }
            }
        };
        let start = self.position(from).max(0.);
        let stop = start + (to - from) * self.rate;
        if start < end {
            add(start, stop.min(end));
            if self.repeat && stop > end {
                // Once a full cycle is included, further wraps add no frames.
                add(lo + fade, (lo + fade + (stop - end)).min(end));
            }
        }
        parts
    }
    pub(super) fn envelope(&self, time: f64, remaining: f32) -> f32 {
        if self.raw {
            return self.gain;
        }
        let fade = (time as f32 / self.fade_in.max(0.001)).min(1.)
            * (remaining / self.fade_out.max(0.002)).min(1.);
        self.gain
            * if self.equal {
                (fade * TAU * 0.25).sin()
            } else {
                fade
            }
    }
    pub fn peak(&self, from: f64, to: f64, end: f64) -> f32 {
        let count = self.sample.frames.len();
        let pos = self.position(from);
        if pos >= count as f64 {
            return 0.;
        }
        let length = ((to - from) * self.rate).ceil().max(1.) as usize;
        let start = pos as usize;
        let range = |a, b| {
            if self.reverse {
                self.sample.peak(count - b, count - a)
            } else {
                self.sample.peak(a, b)
            }
        };
        let mut peak = range(start, (start + length).min(count));
        if self.repeat && start + length > count {
            peak = peak.max(range(0, (start + length - count).min(count)))
        }
        peak * self.envelope((from + to) / 2., (end - (from + to) / 2.) as f32)
    }
    /// One stored frame. `seam` is the loop to read through, if any.
    fn stored(&self, index: isize, seam: Option<(f64, f64)>, wrapped: bool) -> Frame {
        let count = self.count();
        let mut i = index;
        if let Some((a, b)) = seam {
            if i as f64 >= b {
                i = (a + (i as f64 - b)).round() as isize;
            } else if wrapped && (i as f64) < a {
                i = (b - (a - i as f64)).round() as isize;
            }
        }
        if i < 0 || i as usize >= count {
            return [0.; 2];
        }
        let i = i as usize;
        if let Some(w) = &self.windows {
            return w.read(&self.sample.frames, i);
        }
        self.sample.frames[if self.reverse { count - 1 - i } else { i }]
    }
    /// The recording between its samples.
    fn between(&self, pos: f64, seam: Option<(f64, f64)>, wrapped: bool) -> Frame {
        let pos = pos.max(0.);
        let i = pos as usize;
        let frac = pos - i as f64;
        // On a sample the sinc is that sample. Offsets are stored in single
        // precision, so at the original speed allow for their rounding.
        let near = if self.ratio == 1. { 1e-3 } else { 1e-6 };
        if self.ratio <= 1. && (frac < near || frac > 1. - near) {
            let i = (i + usize::from(frac > 0.5)).min(self.count() - 1);
            return self.stored(i as isize, seam, wrapped);
        }
        let inside = i >= BEFORE
            && i + AFTER < self.count()
            && seam.is_none_or(|(a, b)| (i - BEFORE) as f64 >= a && (i + AFTER) as f64 <= b);
        if inside && (self.windows.is_some() || !self.reverse) {
            let part = i - BEFORE..i + AFTER;
            let frames = &self.sample.frames;
            let slice = match &self.windows {
                Some(w) => w.slice(frames, part),
                None => frames.get(part),
            };
            if let Some(x) = slice.and_then(|s| s.try_into().ok()) {
                return self.kernel.read(x, frac);
            }
        }
        let first = i as isize - BEFORE as isize;
        let x = std::array::from_fn(|j| self.stored(first + j as isize, seam, wrapped));
        self.kernel.read(&x, frac)
    }
    pub(super) fn frame(&self, time: f64, remaining: f32) -> Frame {
        let count = self.count() as f64;
        let pos = self.position(time);
        if pos >= count {
            return [0.; 2];
        }
        let g = self.envelope(time, remaining);
        let region = self.looped.filter(|&(a, b, _)| self.repeat && b > a);
        let fade = region.map_or(0., |(a, b, x)| x.min((b - a) * 0.5));
        let seam =
            (self.repeat && fade <= 0.).then(|| region.map_or((0., count), |(a, b, _)| (a, b)));
        let wrapped = self.offset + time * self.rate > pos;
        let body = self.between(pos, seam, wrapped);
        if let Some((lo, hi, _)) = region
            && fade > 0.
            && pos >= hi - fade
            && pos < hi
        {
            let t = ((pos - hi + fade) / fade) as f32;
            let head = self.between(lo + pos - hi + fade, None, false);
            return std::array::from_fn(|k| (body[k] * (1. - t) + head[k] * t) * g);
        }
        body.map(|v| v * g)
    }
}

#[test]
fn another_sample_rate_keeps_its_treble_and_adds_no_aliases() {
    const OUT: usize = 48_000;
    // The level of one frequency in a window that hides leakage.
    let level = |x: &[f32], hz: f64| {
        let (mut re, mut im, mut sum) = (0f64, 0f64, 0f64);
        for (n, v) in x.iter().enumerate() {
            let t = std::f64::consts::TAU * n as f64;
            let p = t / x.len() as f64;
            let w =
                0.35875 - 0.48829 * p.cos() + 0.14128 * (2. * p).cos() - 0.01168 * (3. * p).cos();
            let (s, c) = (t * hz / OUT as f64).sin_cos();
            re += f64::from(*v) * w * c;
            im += f64::from(*v) * w * s;
            sum += w;
        }
        20. * (2. * re.hypot(im) / sum).max(1e-12).log10()
    };
    for hz in [1_000f64, 5_000., 10_000., 15_000.] {
        let tone = (0..44_100)
            .map(|n| [(std::f64::consts::TAU * hz * n as f64 / 44_100.).sin() as f32; 2]);
        let audio = Sample::transient(tone.collect(), 44_100);
        let mut r = Recording::new(audio, &Clip::new("", 0., 1.));
        r.raw = true;
        r.tune(OUT as u32, 1.);
        let y: Vec<_> = (4_800..OUT - 4_800)
            .map(|n| r.frame(n as f64 / OUT as f64, 1.)[0])
            .collect();
        assert!(level(&y, hz).abs() < 0.1, "{hz}: {}", level(&y, hz));
        // Images fold around the output's own limit.
        let image = 44_100. - hz;
        let folded = if image > 24_000. {
            48_000. - image
        } else {
            image
        };
        assert!(level(&y, folded) < -70., "{hz}: {}", level(&y, folded));
    }
}
#[test]
fn whole_sample_reads_are_exact_and_fractions_keep_their_level() {
    let tone = |hz: f32| (0..48_000).map(move |n| [(TAU * hz * n as f32 / 48_000.).sin(); 2]);
    let audio = Sample::transient(tone(15_000.).collect(), 48_000);
    let mut c = Clip::new("", 0., 1.);
    c.offset = 0.1;
    let mut r = Recording::new(audio.clone(), &c);
    r.raw = true;
    r.tune(48_000, 1.);
    for n in 0..1_000 {
        assert_eq!(r.frame(n as f64 / 48_000., 1.), audio.frames[4_800 + n]);
    }
    // Half a sample off, the worst place for a straight line between samples.
    r.offset = 4_800.5;
    let rms = |x: Vec<f32>| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let y = rms((0..4_800)
        .map(|n| r.frame(n as f64 / 48_000., 1.)[0])
        .collect());
    assert!((20. * (y * 2f32.sqrt()).log10()).abs() < 0.1, "{y}");
    // Played an octave up, a tone above the new limit is gone, not folded.
    let mut c = Clip::new("", 0., 1.);
    c.semitones = 12.;
    let mut r = Recording::new(Sample::transient(tone(19_000.).collect(), 48_000), &c);
    r.raw = true;
    r.tune(48_000, 1.);
    let y = rms((100..4_800)
        .map(|n| r.frame(n as f64 / 48_000., 1.)[0])
        .collect());
    assert!(y < 0.003, "{y}");
}
#[test]
fn a_loop_without_a_crossfade_does_not_dip_at_its_seam() {
    // 100 samples hold whole cycles, so the loop is seamless.
    let audio = Sample::transient(
        (0..100)
            .map(|n| [(TAU * n as f32 / 20.).sin(); 2])
            .collect(),
        48_000,
    );
    let mut c = Clip::new("", 0., 1.);
    c.repeat = true;
    let mut r = Recording::new(audio, &c);
    r.raw = true;
    r.offset = 0.5;
    for n in 20..400 {
        let want = (TAU * (n as f32 + 0.5) / 20.).sin();
        let got = r.frame(n as f64 / 48_000., 1.)[0];
        assert!((got - want).abs() < 0.002, "{n}: {got} {want}");
    }
}
