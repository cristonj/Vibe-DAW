use super::*;
impl Recording {
    pub fn new(sample: Arc<Sample>, c: &Clip) -> Self {
        Self::prepared(
            crate::dsp::stretch::prepared(&sample, c, &Clock::new(120., &[])),
            c,
        )
    }
    pub(crate) fn prepared(data: crate::dsp::stretch::Prepared, c: &Clip) -> Self {
        let sample = data.sample;
        let rate = sample.rate as f64;
        let self_sample = &sample;
        let looped = data.looped.map(|(a, b, x)| {
            (
                a * rate,
                (b * rate).min(self_sample.frames.len() as f64),
                x * rate,
            )
        });
        Self {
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
        }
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
                pos % self.sample.frames.len() as f64
            }
        } else {
            pos
        }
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
    pub(super) fn frame(&self, time: f64, remaining: f32) -> Frame {
        let count = self.sample.frames.len();
        let pos = self.position(time);
        if pos >= count as f64 {
            return [0.; 2];
        }
        let i = pos as usize;
        let frac = pos.fract() as f32;
        let read = |index| {
            self.sample.frames[if self.reverse {
                count - 1 - index
            } else {
                index
            }]
        };
        let a = read(i);
        let b = read((i + 1).min(count - 1));
        let g = self.envelope(time, remaining);
        if self.repeat
            && let Some((lo, hi, x)) = self.looped
        {
            let x = x.min((hi - lo) * 0.5);
            if x > 0. && pos >= hi - x && pos < hi {
                let t = ((pos - hi + x) / x) as f32;
                let head = read(((lo + pos - hi + x) as usize).min(count - 1));
                return std::array::from_fn(|k| {
                    ((a[k] + (b[k] - a[k]) * frac) * (1. - t) + head[k] * t) * g
                });
            }
        }
        std::array::from_fn(|k| (a[k] + (b[k] - a[k]) * frac) * g)
    }
}
