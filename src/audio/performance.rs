//! Compile pitch into integrated source time so arbitrary seeks preserve phase.
use super::*;
use crate::model::Control;
use Articulation::*;
struct Layer {
    audio: Recording,
    end: f64,
    pan: f32,
}
pub(super) struct Performance {
    table: Vec<(f64, f32)>,
    stride: u64,
    layers: Option<Vec<Layer>>,
    adsr: [f32; 4],
    expression: Expression,
}
fn value(c: &Clip, key: Control, b: f32, default: f32) -> f32 {
    let mut prev = None;
    let mut next = None;
    for p in c.controls.iter().filter(|p| p.control == key) {
        if p.beat <= b {
            if prev.is_none_or(|q: &ControlPoint| q.beat < p.beat) {
                prev = Some(p)
            }
        } else if next.is_none_or(|q: &ControlPoint| q.beat > p.beat) {
            next = Some(p)
        }
    }
    let Some(p) = prev else { return default };
    if p.glide
        && let Some(q) = next
    {
        return p.value + (q.value - p.value) * (b - p.beat) / (q.beat - p.beat);
    }
    p.value
}
pub(super) fn duration(c: &Clip, n: &Note) -> f32 {
    let mut d = match n.expression.articulation {
        Staccato => n.duration * 0.45,
        Mute => n.duration.min(0.12),
        Legato => c
            .notes
            .iter()
            .filter(|q| q.start > n.start)
            .map(|q| q.start - n.start)
            .min_by(f32::total_cmp)
            .unwrap_or(n.duration),
        _ => n.duration,
    };
    if value(c, Control::Sustain, n.start + d, 0.) >= 0.5 {
        d = c
            .controls
            .iter()
            .filter(|p| p.control == Control::Sustain && p.beat > n.start + d && p.value < 0.5)
            .map(|p| p.beat - n.start)
            .fold(c.length - n.start, f32::min)
    }
    d
}
impl Performance {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn compile(
        e: &mut Event,
        t: &Track,
        p: &Project,
        c: &Clip,
        n: &Note,
        sr: u32,
        clock: &Clock,
    ) {
        if t.sampler.is_none() && n.expression.is_default() && c.controls.is_empty() {
            return;
        }
        let mut exp = n.expression;
        if exp.articulation == Slide
            && let Some(last) = c
                .notes
                .iter()
                .filter(|q| q.start < n.start)
                .max_by(|a, b| a.start.total_cmp(&b.start))
        {
            exp.bend_from += last.pitch as f32 - n.pitch as f32
        }
        let mut adsr = [0., 0., 1., 0.];
        let layers = t.sampler.as_ref().map(|s| {
            adsr = [s.attack, s.decay, s.sustain, s.release];
            let mut layers = vec![];
            let mut longest = 0.;
            for z in &s.zones {
                if !(z.low..=z.high).contains(&n.pitch)
                    || !(z.velocity_low..=z.velocity_high).contains(&n.velocity)
                {
                    continue;
                }
                let sample = p.samples[z.sample].clone();
                let mut slice = Clip::new("", 0., 1.);
                slice.offset = z.start;
                slice.gain_db = z.gain_db;
                slice.semitones = n.pitch as f32 - z.root as f32 + z.tune;
                slice.loop_region = z.looped;
                slice.repeat = z.looped.is_some() && !s.one_shot;
                let end = if z.end > 0. {
                    z.end.min(sample.seconds())
                } else {
                    sample.seconds()
                };
                if end <= z.start {
                    continue;
                }
                if let Some(region) = &mut slice.loop_region {
                    region.start = region.start.max(z.start);
                    region.end = region.end.min(end);
                    slice.repeat &= region.start < region.end;
                }
                let mut audio = Recording::new(sample, &slice);
                audio.raw = true;
                let end = (end - z.start) as f64 * audio.sample.rate as f64 / audio.rate;
                longest = f64::max(longest, end);
                layers.push(Layer {
                    audio,
                    end,
                    pan: z.pan,
                });
            }
            if s.one_shot {
                e.end = e.start + (longest * sr as f64).ceil() as u64
            } else {
                e.end += (s.release * sr as f32) as u64
            }
            layers
        });
        let length = e.end - e.start;
        let stride = 64.max(length.div_ceil(65536));
        let mut table = Vec::new();
        let mut phase = 0.;
        for i in 0..=length.div_ceil(stride) {
            let age = i * stride;
            let time = age as f64 / sr as f64;
            let b = clock.beat(e.start as f64 / sr as f64 + time) as f32 - c.start;
            let read = |k, d| value(c, k, b, d);
            let progress = (age as f32 / length.max(1) as f32).min(1.);
            let mut bend = exp.bend_from
                + (exp.bend_to - exp.bend_from) * progress
                + read(Control::PitchBend, 0.);
            bend += read(Control::Modulation, read(Control::Cc(1), 0.))
                * 0.5
                * (TAU * 5. * time as f32).sin();
            let mut gain = read(Control::Expression, read(Control::Cc(11), 1.))
                * read(Control::Cc(7), 1.)
                * (1. + 0.5 * (exp.pressure + read(Control::Pressure, 0.)));
            match exp.articulation {
                Accent => gain *= 1.35,
                Mute => gain *= 0.45,
                Pizzicato => gain *= (-12. * time as f32).exp(),
                Tremolo => gain *= 0.55 + 0.45 * (TAU * 8. * time as f32).cos(),
                Trill if (time * 14.) as usize % 2 == 1 => bend += 2.,
                _ => (),
            }
            table.push((phase, gain));
            phase += stride as f64 / sr as f64 * 2f64.powf(bend as f64 / 12.);
        }
        e.performance = Some(Box::new(Self {
            table,
            stride,
            layers,
            adsr,
            expression: exp,
        }))
    }
    pub(super) fn frame(
        &self,
        e: &Event,
        sound: Sound,
        age: u64,
        time: f64,
        remaining: f32,
    ) -> Frame {
        let i = (age / self.stride) as usize;
        let frac = (age % self.stride) as f64 / self.stride as f64;
        let &(a, g) = self
            .table
            .get(i)
            .unwrap_or_else(|| self.table.last().unwrap());
        let &(b, h) = self.table.get(i + 1).unwrap_or(&(a, g));
        let pos = a + (b - a) * frac;
        let exp = self.expression;
        let gain = (g + (h - g) * frac as f32) * e.velocity;
        let pan = |x: Frame, p: f32| [x[0] * (1. - p.max(0.)), x[1] * (1. + p.min(0.))];
        let mut mix = [0.; 2];
        if let Some(layers) = &self.layers {
            let [attack, decay, sustain, release] = self.adsr;
            let t = time as f32;
            let env = if t < attack {
                t / attack
            } else {
                sustain + (1. - sustain) * (1. - (t - attack) / decay.max(0.0001)).max(0.)
            } * (remaining / release.max(0.0001)).min(1.);
            for l in layers {
                if pos < l.end || l.audio.repeat {
                    let mut x = l.audio.frame(pos, remaining);
                    let tone = if exp.articulation == Mute {
                        -1.
                    } else {
                        2. * exp.timbre - 1.
                    };
                    if tone != 0. {
                        let prev = l.audio.frame((pos - 1. / l.audio.rate).max(0.), remaining);
                        x = std::array::from_fn(|k| x[k] + tone * 0.5 * (x[k] - prev[k]));
                    }
                    let x = pan(x, l.pan);
                    for k in 0..2 {
                        mix[k] += x[k] * env
                    }
                }
            }
        } else {
            let phase = (pos * e.hz as f64).fract() as f32;
            let signal = if sound == Sound::Drums {
                drum(e.pitch, pos as f32, age as u32)
            } else {
                synth(sound, phase, time as f32, remaining)
            };
            let dark = if exp.articulation == Mute {
                0.9
            } else {
                (1. - 2. * exp.timbre).max(0.)
            };
            let signal = signal + (exp.timbre - 0.5).max(0.) * signal * (phase * TAU * 2.).sin();
            mix = [signal * (1. - dark)
                + dark * (phase * TAU).sin() * (remaining * 100.).min(1.) * 0.2;
                2]
        }
        pan(mix.map(|v| v * gain), exp.pan)
    }
}
