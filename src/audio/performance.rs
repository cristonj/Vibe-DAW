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
    timbre: Option<timbre::Timbre>,
    expression: Expression,
}
/// Build once per clip. Point order on equal beats matters (first wins),
/// as does note order within a chord (slides use the last note).
pub(super) struct Index {
    lanes: [Vec<ControlPoint>; 8],
    releases: Vec<f32>,
    starts: Vec<(f32, u8)>,
}

impl Index {
    fn lane(key: Control) -> Option<usize> {
        Some(match key {
            Control::PitchBend => 0,
            Control::Modulation => 1,
            Control::Expression => 2,
            Control::Sustain => 3,
            Control::Pressure => 4,
            Control::Cc(1) => 5,
            Control::Cc(7) => 6,
            Control::Cc(11) => 7,
            _ => return None,
        })
    }
    pub(super) fn new(c: &Clip) -> Self {
        let mut lanes: [Vec<ControlPoint>; 8] = Default::default();
        let mut releases = Vec::new();
        for &p in &c.controls {
            if let Some(i) = Self::lane(p.control) {
                lanes[i].push(p);
            }
            if p.control == Control::Sustain && p.value < 0.5 {
                releases.push(p.beat);
            }
        }
        for lane in &mut lanes {
            lane.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            lane.dedup_by(|a, b| a.beat == b.beat);
        }
        releases.sort_unstable_by(f32::total_cmp);
        let mut starts = Vec::new();
        if c.notes
            .iter()
            .any(|n| matches!(n.expression.articulation, Legato | Slide))
        {
            starts.extend(c.notes.iter().map(|n| (n.start, n.pitch)));
            starts.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        Self {
            lanes,
            releases,
            starts,
        }
    }

    fn value(&self, key: Control, b: f32, default: f32) -> f32 {
        let Some(lane) = Self::lane(key).map(|i| &self.lanes[i]) else {
            return default;
        };
        Self::at(lane, lane.partition_point(|p| p.beat <= b), b, default)
    }
    fn at(lane: &[ControlPoint], i: usize, b: f32, default: f32) -> f32 {
        if i == 0 {
            return default;
        }
        let p = lane[i - 1];
        if p.glide
            && let Some(q) = lane.get(i)
        {
            return p.value + (q.value - p.value) * (b - p.beat) / (q.beat - p.beat);
        }
        p.value
    }

    /// Semitones from a slide back to the note it comes from.
    fn interval(&self, n: &Note) -> f32 {
        if n.expression.articulation != Slide {
            return 0.;
        }
        self.starts[..self.starts.partition_point(|q| q.0 < n.start)]
            .last()
            .map_or(0., |q| f32::from(q.1) - f32::from(n.pitch))
    }
    /// What a plug-in has to be told about a note besides its key.
    pub(super) fn touch(&self, n: &Note) -> Option<Box<rack::Touch>> {
        let touch = rack::Touch {
            expression: n.expression,
            interval: self.interval(n),
        };
        touch.matters().then(|| Box::new(touch))
    }
    /// Every point of a control, with the ones in between where it glides.
    pub(super) fn steps(&self, c: &Clip, each: f32, mut put: impl FnMut(Control, f32, f32)) {
        for (i, p) in c.controls.iter().enumerate() {
            put(p.control, p.beat, p.value);
            // Later points of the same control are further along the sorted list.
            let next = c.controls[i + 1..].iter().find(|q| q.control == p.control);
            if let Some(q) = next.filter(|q| p.glide && q.beat > p.beat && q.value != p.value) {
                let n = ((q.beat - p.beat) / each).ceil().clamp(1., 2048.) as usize;
                for k in 1..n {
                    let t = k as f32 / n as f32;
                    let value = p.value + (q.value - p.value) * t;
                    put(p.control, p.beat + (q.beat - p.beat) * t, value);
                }
            }
        }
    }

    pub(super) fn duration(&self, c: &Clip, n: &Note) -> f32 {
        let d = match n.expression.articulation {
            Staccato => n.duration * 0.45,
            Mute => n.duration.min(0.12),
            Legato => self
                .starts
                .get(self.starts.partition_point(|q| q.0 <= n.start))
                .map_or(n.duration, |q| q.0 - n.start),
            _ => n.duration,
        };
        if self.value(Control::Sustain, n.start + d, 0.) < 0.5 {
            return d;
        }
        let i = self.releases.partition_point(|&b| b <= n.start + d);
        self.releases
            .get(i)
            .copied()
            .unwrap_or(c.length)
            .min(c.length)
            - n.start
    }
}
impl Performance {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn compile(
        e: &mut Event,
        t: &Track,
        p: &Project,
        c: &Clip,
        index: &Index,
        n: &Note,
        sr: u32,
        clock: &Clock,
    ) {
        // Drums have no tone, and a sampler replaces the voice.
        let tone = t.tone.as_ref().filter(|_| t.sampler.is_none());
        let tone = tone.filter(|_| crate::model::Tone::of(t.sound).is_some());
        let steady = n.expression.is_default() && c.controls.is_empty();
        if t.sampler.is_none() && tone.is_none() && steady {
            return;
        }
        let exp = n.expression;
        let interval = index.interval(n);
        let mut adsr = [0., 0., 1., 0.];
        let mut layers = t.sampler.as_ref().map(|s| {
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
        let timbre = tone.map(|tone| {
            e.end += timbre::Timbre::after(t.sound, tone, sr);
            timbre::Timbre::new(t.sound, tone, e.hz, sr)
        });
        let length = e.end - e.start;
        let stride = if steady && layers.is_none() {
            // One straight line from start to end.
            length.max(1)
        } else {
            64.max(length.div_ceil(65536))
        };
        let mut table = Vec::with_capacity(length.div_ceil(stride) as usize + 1);
        // A note's control samples advance monotonically. Seek once per lane,
        // then visit only points actually crossed by this note.
        let mut cursors = [0usize; 8];
        let mut phase = 0.;
        let mut top = 1f64;
        for i in 0..=length.div_ceil(stride) {
            let age = i * stride;
            let time = age as f64 / sr as f64;
            let b = clock.beat(e.start as f64 / sr as f64 + time) as f32 - c.start;
            let mut read = |k, d| {
                let id = Index::lane(k).unwrap();
                let lane = &index.lanes[id];
                if lane.is_empty() {
                    return d;
                }
                let cursor = &mut cursors[id];
                if i == 0 {
                    *cursor = lane.partition_point(|p| p.beat <= b);
                } else {
                    while lane.get(*cursor).is_some_and(|p| p.beat <= b) {
                        *cursor += 1;
                    }
                }
                Index::at(lane, *cursor, b, d)
            };
            let progress = (age as f32 / length.max(1) as f32).min(1.);
            let mut bend = exp.bend_from
                + (exp.bend_to - exp.bend_from) * progress
                + exp.slide(interval, progress)
                + read(Control::PitchBend, 0.);
            let wheel = read(Control::Cc(1), 0.);
            bend += read(Control::Modulation, wheel) * 0.5 * (TAU * 5. * time as f32).sin();
            let expression = read(Control::Cc(11), 1.);
            let mut gain = read(Control::Expression, expression)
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
            let bent = 2f64.powf(bend as f64 / 12.);
            top = top.max(bent);
            phase += stride as f64 / sr as f64 * bent;
        }
        for l in layers.iter_mut().flatten() {
            l.audio.tune(sr, top);
        }
        e.performance = Some(Box::new(Self {
            table,
            stride,
            layers,
            adsr,
            timbre,
            expression: exp,
        }))
    }
    /// How far into the note its pitch is laid down, in frames.
    pub(super) fn known(&self) -> u64 {
        (self.table.len() as u64 - 1) * self.stride
    }
    /// Lays down pitch and level from `age` on. What was heard stays as it was,
    /// so a bend continues the wave where it is.
    pub(super) fn steer(
        &mut self,
        age: u64,
        ahead: u64,
        rate: u32,
        [bend, vibrato]: [f32; 2],
        gain: f32,
    ) {
        let step = self.stride as f64 / rate as f64;
        if age == 0 {
            self.table.truncate(1);
            self.table[0].1 = gain;
        } else {
            self.table.truncate((age / self.stride) as usize + 2);
        }
        let mut place = self.table[self.table.len() - 1].0;
        for i in self.table.len() as u64..=(age + ahead).div_ceil(self.stride) {
            let time = (i - 1) as f64 * step;
            let sway = vibrato * 0.5 * (TAU * 5. * time as f32).sin();
            place += step * 2f64.powf((bend + sway) as f64 / 12.);
            self.table.push((place, gain));
        }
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
            } else if let Some(timbre) = &self.timbre {
                timbre.sound(pos * e.hz as f64, time as f32, remaining)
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

#[test]
fn index_handles_unsorted_chords_duplicate_points_and_pedal_release() {
    let mut c = Clip::new("take", 0., 8.);
    for b in [4., 0., 0., 2.] {
        c.add(60, b, 0.5, 0.7);
    }
    for (beat, value) in [(3., 0.), (1., 1.), (1., 0.)] {
        c.controls.push(ControlPoint {
            control: Control::Sustain,
            beat,
            value,
            glide: false,
        });
    }
    let mut n = Note::new(60, 0., 0.5, 0.7);
    n.expression.articulation = Legato;
    c.notes.push(n);
    let index = Index::new(&c);
    assert_eq!(index.value(Control::Sustain, 1., 0.), 1.);
    assert_eq!(index.duration(&c, &n), 3.);
    c.controls.clear();
    assert_eq!(Index::new(&c).duration(&c, &n), 2.);
}
