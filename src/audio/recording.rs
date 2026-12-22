use super::*;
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
            // Include the second interpolation frame and the loop's crossfade head.
            parts.push(start as usize..((stop + 2.) as usize).min(count));
            if fade > 0. && stop > end - fade {
                let first = lo + (start - end + fade).max(0.);
                parts.push(first as usize..((lo + stop - end + fade + 2.) as usize).min(count));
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
    pub(super) fn frame(&self, time: f64, remaining: f32) -> Frame {
        let count = self.count();
        let pos = self.position(time);
        if pos >= count as f64 {
            return [0.; 2];
        }
        let i = pos as usize;
        let frac = pos.fract() as f32;
        let read = |index| {
            if let Some(w) = &self.windows {
                return w.read(&self.sample.frames, index);
            }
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
