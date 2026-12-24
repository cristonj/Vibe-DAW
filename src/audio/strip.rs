//! Optional strip. Delay memory and filter coefficients are built off the render thread.
use super::*;
#[derive(Default)]
struct Filter {
    z: [Frame; 2],
    c: [f32; 5],
}
impl Filter {
    fn set(&mut self, b: Band, sr: f32) {
        use BandKind::*;
        let (s, c) = (TAU * (b.freq / sr).min(0.49)).sin_cos();
        let a = s / (2. * b.q);
        let g = db(b.gain_db * 0.5);
        let r = 2. * g.sqrt() * a;
        let (u, v) = (g + 1., g - 1.);
        let [b0, b1, b2, a0, a1, a2] = match b.kind {
            Peak => [
                1. + a * g,
                -2. * c,
                1. - a * g,
                1. + a / g,
                -2. * c,
                1. - a / g,
            ],
            Notch => [1., -2. * c, 1., 1. + a, -2. * c, 1. - a],
            LowPass => [
                (1. - c) * 0.5,
                1. - c,
                (1. - c) * 0.5,
                1. + a,
                -2. * c,
                1. - a,
            ],
            HighPass => [
                (1. + c) * 0.5,
                -1. - c,
                (1. + c) * 0.5,
                1. + a,
                -2. * c,
                1. - a,
            ],
            LowShelf => [
                g * (u - v * c + r),
                2. * g * (v - u * c),
                g * (u - v * c - r),
                u + v * c + r,
                -2. * (v + u * c),
                u + v * c - r,
            ],
            HighShelf => [
                g * (u + v * c + r),
                -2. * g * (v + u * c),
                g * (u + v * c - r),
                u - v * c + r,
                2. * (v - u * c),
                u - v * c - r,
            ],
        };
        self.c = [b0, b1, b2, -a1, -a2].map(|x| x / a0);
    }
    fn run(&mut self, x: Frame) -> Frame {
        let [a, b, c, d, e] = self.c;
        std::array::from_fn(|k| {
            let y = x[k] * a + self.z[0][k];
            self.z[0][k] = x[k] * b + d * y + self.z[1][k];
            self.z[1][k] = x[k] * c + e * y;
            y
        })
    }
}
#[derive(Default)]
struct Memory {
    filters: [Filter; 9],
    gate: f32,
    hold: usize,
    compression: f32,
    limit: f32,
    wait: usize,
    index: usize,
    /// Frames written since the last jump. Anything older belongs to another place.
    fresh: usize,
    echo: Vec<Frame>,
    low: Frame,
    high: Frame,
    pre: Vec<Frame>,
    room: [Vec<f32>; 8],
    damped: [f32; 8],
    bass: Frame,
    look: Vec<Frame>,
    last: Frame,
    blend: u32,
    anchor: Frame,
}
#[derive(Default)]
struct Coefficients {
    gate_threshold: f32,
    gate_floor: f32,
    gate_attack: f32,
    gate_release: f32,
    comp_attack: f32,
    comp_release: f32,
    echo_low: f32,
    echo_high: f32,
    room_low: f32,
    lengths: [usize; 8],
    feedback: [f32; 8],
    ceiling: f32,
    limit_release: f32,
}
pub(super) struct Strip {
    coeff: Coefficients,
    pub(super) cfg: ChannelFx,
    sr: f32,
    m: Memory,
}
type Unit = Option<Box<Strip>>;
pub(super) fn prepare(cfg: &ChannelFx, sr: u32, force: bool) -> Unit {
    change(cfg, sr, force, None)
}
/// Retain delay lines in the playing strip. Only newly enabled effects need storage.
pub(super) fn change(cfg: &ChannelFx, sr: u32, force: bool, previous: Option<&ChannelFx>) -> Unit {
    if !force && cfg.is_default() {
        return None;
    }
    let mut m = Memory {
        limit: 1.,
        ..Memory::default()
    };
    if cfg.echo.is_some() && previous.is_none_or(|p| p.echo.is_none()) {
        m.echo = vec![[0.; 2]; 16 * sr as usize + 1]
    }
    if cfg.reverb.is_some() && previous.is_none_or(|p| p.reverb.is_none()) {
        m.pre = vec![[0.; 2]; sr as usize / 4 + 1];
        m.room = std::array::from_fn(|_| vec![0.; sr as usize / 10 + 1]);
    }
    if cfg.limiter_db.is_some() && previous.is_none_or(|p| p.limiter_db.is_none()) {
        m.look = vec![[0.; 2]; (sr as usize / 1000).max(1)]
    }
    let mut unit = Box::new(Strip {
        cfg: cfg.clone(),
        coeff: Default::default(),
        sr: sr as f32,
        m,
    });
    unit.configure();
    Some(unit)
}
pub(super) fn install(current: &mut Unit, new: &mut Unit) {
    if let (Some(a), Some(b)) = (&mut *current, &mut *new) {
        if a.cfg != b.cfg {
            a.m.anchor = a.m.last;
            a.m.blend = (a.sr / 250.) as u32;
        }
        std::mem::swap(&mut a.cfg, &mut b.cfg);
        if a.m.echo.is_empty() {
            std::mem::swap(&mut a.m.echo, &mut b.m.echo)
        }
        if a.m.pre.is_empty() {
            std::mem::swap(&mut a.m.pre, &mut b.m.pre);
            std::mem::swap(&mut a.m.room, &mut b.m.room)
        }
        if a.m.look.is_empty() {
            std::mem::swap(&mut a.m.look, &mut b.m.look)
        }
        std::mem::swap(&mut a.coeff, &mut b.coeff);
        for (filter, update) in a.m.filters.iter_mut().zip(&b.m.filters) {
            filter.c = update.c;
        }
    } else {
        std::mem::swap(current, new)
    }
}
impl Strip {
    /// Forgets what played before a jump. Delay lines keep their old contents, too
    /// long to wipe here, and stay silent until they are written again.
    pub(super) fn reset(&mut self) {
        let m = &mut self.m;
        for f in &mut m.filters {
            f.z = Default::default();
        }
        (m.gate, m.hold, m.compression) = (0., 0, 0.);
        (m.limit, m.wait, m.blend, m.fresh) = (1., 0, 0, 0);
        (m.low, m.high, m.bass) = Default::default();
        m.damped = Default::default();
        m.look.fill([0.; 2]);
    }
    /// Decibels the gate, the compressor and the limiter take off right now.
    pub(super) fn reduction(&self) -> [f32; 3] {
        let (c, m) = (&self.cfg, &self.m);
        let lost = |gain: f32| -20. * gain.clamp(1e-4, 1.).log10();
        [
            c.gate.map_or(0., |_| lost(m.gate)),
            // Makeup gain is not part of it.
            c.compressor
                .map_or(0., |g| lost(1. + g.mix * (db(-m.compression) - 1.))),
            c.limiter_db.map_or(0., |_| lost(m.limit)),
        ]
    }
    fn configure(&mut self) {
        let sr = self.sr;
        let a = &mut self.coeff;
        let slew = |ms: f32| 1. - (-1000. / (sr * ms.max(0.01))).exp();
        let alpha = |hz: f32| 1. - (-TAU * hz / sr).exp();
        if let Some(g) = self.cfg.gate {
            a.gate_threshold = db(g.threshold_db);
            a.gate_floor = db(g.floor_db);
            a.gate_attack = slew(g.attack_ms);
            a.gate_release = slew(g.release_ms);
        }
        if let Some(g) = self.cfg.compressor {
            a.comp_attack = slew(g.attack_ms);
            a.comp_release = slew(g.release_ms);
        }
        if let Some(e) = self.cfg.echo {
            a.echo_low = alpha(e.low_cut);
            a.echo_high = alpha(e.high_cut);
        }
        if let Some(r) = self.cfg.reverb {
            a.room_low = alpha(r.low_cut);
            a.lengths = [29, 31, 37, 41, 43, 47, 53, 59]
                .map(|ms| (((ms as f32 * sr * 0.001) * (0.45 + r.size)) as usize).max(1));
            a.feedback = a.lengths.map(|d| db(-60. * d as f32 / (sr * r.decay)));
        }
        if let Some(db_limit) = self.cfg.limiter_db {
            a.ceiling = db(db_limit);
            a.limit_release = alpha(3.);
        }
        if let Some(freq) = self.cfg.high_pass {
            self.m.filters[0].set(
                Band {
                    kind: BandKind::HighPass,
                    freq,
                    gain_db: 0.,
                    q: 0.707,
                },
                self.sr,
            )
        }
        for (i, b) in self.cfg.eq.iter().enumerate() {
            self.m.filters[i + 1].set(*b, self.sr)
        }
    }
    pub(super) fn automate(&mut self, a: &Automation, beat: f32) {
        use AutomationTarget::*;
        for l in a.active() {
            let v = l.at(beat);
            match l.target {
                Width => self.cfg.width = v,
                HighPass if self.cfg.high_pass != Some(v) => {
                    self.cfg.high_pass = Some(v);
                    self.m.filters[0].set(
                        Band {
                            kind: BandKind::HighPass,
                            freq: v,
                            gain_db: 0.,
                            q: 0.707,
                        },
                        self.sr,
                    );
                }
                EqGain(i) => {
                    if let Some(b) = self.cfg.eq.get_mut(i as usize)
                        && b.gain_db != v
                    {
                        b.gain_db = v;
                        self.m.filters[i as usize + 1].set(*b, self.sr);
                    }
                }
                CompThreshold => {
                    if let Some(c) = &mut self.cfg.compressor {
                        c.threshold_db = v
                    }
                }
                EchoFeedback => {
                    if let Some(e) = &mut self.cfg.echo {
                        e.feedback = v
                    }
                }
                ReverbDecay => {
                    if let Some(r) = &mut self.cfg.reverb
                        && r.decay != v
                    {
                        r.decay = v;
                        self.coeff.feedback = self
                            .coeff
                            .lengths
                            .map(|d| db(-60. * d as f32 / (self.sr * v)));
                    }
                }
                _ => (),
            }
        }
    }
    pub(super) fn before(&mut self, mut x: Frame) -> Frame {
        let c = &self.cfg;
        let m = &mut self.m;
        if c.invert_left {
            x[0] = -x[0]
        }
        if c.invert_right {
            x[1] = -x[1]
        }
        if c.high_pass.is_some() {
            x = m.filters[0].run(x)
        }
        for f in &mut m.filters[1..1 + c.eq.len()] {
            x = f.run(x)
        }
        let peak = x[0].abs().max(x[1].abs());
        let a = &self.coeff;
        if let Some(g) = c.gate {
            if peak >= a.gate_threshold {
                m.hold = (g.hold_ms * self.sr / 1000.) as usize + 1
            }
            let (target, coeff) = if m.hold > 0 {
                (1., a.gate_attack)
            } else {
                (a.gate_floor, a.gate_release)
            };
            m.hold = m.hold.saturating_sub(1);
            m.gate += (target - m.gate) * coeff;
            x = x.map(|v| v * m.gate)
        }
        if let Some(g) = c.compressor {
            let over = 20. * (peak.max(1e-9)).log10() - g.threshold_db;
            let k = g.knee_db;
            let reduction = if over.abs() < k * 0.5 {
                (over + k * 0.5).powi(2) / (2. * k)
            } else {
                over.max(0.)
            } * (1. - 1. / g.ratio);
            m.compression += (reduction - m.compression)
                * if reduction > m.compression {
                    a.comp_attack
                } else {
                    a.comp_release
                };
            x = x.map(|v| v * (1. + g.mix * (db(g.makeup_db - m.compression) - 1.)))
        }
        x
    }
    pub(super) fn after(&mut self, mut x: Frame, delay: f32, space: f32, bpm: f32) -> Frame {
        let c = &self.cfg;
        let m = &mut self.m;
        let i = m.index;
        m.index = i.wrapping_add(1);
        let fresh = m.fresh;
        m.fresh = fresh.saturating_add(1);
        let a = &self.coeff;
        if let Some(e) = c.echo {
            let n = m.echo.len();
            let d = ((self.sr * 60. * e.beats / bpm) as usize).clamp(1, n - 1);
            let tap = if fresh >= d {
                m.echo[(i + n - d) % n]
            } else {
                [0.; 2]
            };
            for k in 0..2 {
                let v = tap[if e.ping_pong { 1 - k } else { k }];
                m.low[k] += a.echo_low * (v - m.low[k]);
                m.high[k] += a.echo_high * (v - m.low[k] - m.high[k]);
                m.echo[i % n][k] = x[k] + e.feedback * m.high[k];
                x[k] += delay * m.high[k];
            }
        }
        if let Some(r) = c.reverb {
            let n = m.pre.len();
            m.pre[i % n] = x;
            let d = (self.sr * r.predelay_ms / 1000.) as usize;
            let mut input = if fresh >= d {
                m.pre[(i + n - d) % n]
            } else {
                [0.; 2]
            };
            for (v, b) in input.iter_mut().zip(&mut m.bass) {
                *b += a.room_low * (*v - *b);
                *v -= *b
            }
            for (j, line) in m.room.iter().enumerate() {
                let d = a.lengths[j];
                let v = if fresh >= d { line[i % d] } else { 0. };
                m.damped[j] += (v - m.damped[j]) * (1. - 0.95 * r.damping);
                x[j % 2] += space * v * 0.25;
            }
            let reflected = m.damped.iter().sum::<f32>() * 0.25;
            for (j, line) in m.room.iter_mut().enumerate() {
                let d = a.lengths[j];
                line[i % d] = input[j % 2] + (m.damped[j] - reflected) * a.feedback[j];
            }
        }
        let side = (x[0] - x[1]) * 0.5 * (c.width - 1.);
        x[0] += side;
        x[1] -= side;
        if m.blend > 0 {
            let proportion = m.blend as f32 / (self.sr / 250.).max(1.);
            x = std::array::from_fn(|k| x[k] + (m.anchor[k] - x[k]) * proportion);
            m.blend -= 1;
        }
        m.last = x;
        if c.limiter_db.is_some() {
            let ceiling = a.ceiling;
            let n = m.look.len();
            let target = (ceiling / x[0].abs().max(x[1].abs()).max(1e-9)).min(1.);
            if target <= m.limit {
                m.limit = target;
                m.wait = n
            } else if m.wait > 0 {
                m.wait -= 1
            } else {
                m.limit += (1. - m.limit) * a.limit_release
            }
            std::mem::swap(&mut x, &mut m.look[i % n]);
            x = x.map(|v| (v * m.limit).clamp(-ceiling, ceiling))
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unit(c: ChannelFx) -> Box<Strip> {
        prepare(&c, 48000, false).unwrap()
    }
    #[test]
    fn phase_width_and_ceiling() {
        let mut s = unit(ChannelFx {
            invert_left: true,
            width: 0.,
            limiter_db: Some(-6.),
            ..Default::default()
        });
        for i in 0..500 {
            let x = s.before([4., 0.]);
            let y = s.after(x, 0., 0., 120.);
            assert_eq!(y[0], y[1]);
            assert!(y[0].abs() <= db(-6.));
            if i > 48 {
                assert!(y[0] < 0.)
            }
        }
        // Half of 4 on each side is 2, held to a half.
        assert!((s.reduction()[2] - 12.).abs() < 0.1);
    }
    #[test]
    fn dynamics() {
        let mut s = unit(ChannelFx {
            compressor: Some(Compressor {
                ratio: 4.,
                threshold_db: -20.,
                knee_db: 0.,
                attack_ms: 1.,
                makeup_db: 0.,
                mix: 1.,
                ..Default::default()
            }),
            ..Default::default()
        });
        for _ in 0..2000 {
            s.before([1., 0.]);
        }
        assert!((s.before([1., 0.])[0] - db(-15.)).abs() < 0.001);
        let [gate, taken, limit] = s.reduction();
        assert!((taken - 15.).abs() < 0.01 && gate == 0. && limit == 0.);
        let mut s = unit(ChannelFx {
            gate: Some(Gate {
                threshold_db: -20.,
                floor_db: -60.,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(s.before([0.01; 2])[0] < 0.001)
    }
    #[test]
    fn peak_gain() {
        let mut s = unit(ChannelFx {
            eq: vec![Band {
                kind: BandKind::Peak,
                freq: 1000.,
                q: 1.,
                gain_db: 6.,
            }],
            ..Default::default()
        });
        let peak = (0..4800)
            .map(|i| s.before([(TAU * i as f32 / 48.).sin(); 2])[0])
            .skip(2400)
            .fold(0., f32::max);
        assert!((peak - db(6.)).abs() < 0.001)
    }
}
