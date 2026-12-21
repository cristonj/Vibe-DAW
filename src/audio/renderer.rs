use super::*;
impl Renderer {
    pub fn new(p: &Project, sr: u32, live: bool) -> Self {
        let clock = p.clock();
        let active = audibility(p);
        let mut tracks = Vec::with_capacity(MAX_TRACKS);
        tracks.extend(
            p.tracks
                .iter()
                .enumerate()
                // Keep the compiled score for muted live tracks. Switching Solo
                // should never rebuild the entire song or cut an unrelated tail.
                .map(|(i, t)| {
                    let audible = active[i];
                    (i, Channel::new(t, p, sr, clock.clone(), audible))
                }),
        );
        let frame = |beat: f32| (clock.seconds(beat as f64) * sr as f64).round() as u64;
        let tail = live::tail(p, sr);
        let mut engine = Self {
            tracks,
            strip: strip::prepare(&p.master_fx, sr, false),
            graph: graph(p, sr),
            env: [0.; MAX_TRACKS],
            dry: false,
            peaks: [0.; MAX_TRACKS],
            rate: sr as f64,
            clock: clock.clone(),
            position: 0,
            end: frame(p.beats()) + tail,
            cycle: (live && p.repeat).then(|| (frame(p.loop_start), frame(p.loop_end))),
            master: Gain::new([db(p.master_db)]),
        };
        engine.include_releases();
        engine
    }
    pub(super) fn include_releases(&mut self) {
        for (_, ch) in &self.tracks {
            if let Some(e) = ch.events.last() {
                self.end = self.end.max(e.through)
            }
        }
    }
    pub fn seek(&mut self, beat: f32) {
        self.env.fill(0.);
        self.position = (self.clock.seconds(beat as f64) * self.rate).round() as u64;
        for (_, t) in &mut self.tracks {
            t.seek(self.position, true)
        }
    }
    #[cfg(test)]
    pub fn refresh(&mut self, before: &Project, after: &Project) {
        let mut patch = live::Compiler::default().prepare(before, after, self.rate as u32);
        patch.apply(self);
    }
    pub(super) fn beat(&self) -> f32 {
        (self.clock.beat(self.position as f64 / self.rate)) as f32
    }
    pub fn next(&mut self) -> Option<Frame> {
        if let Some((start, end)) = self.cycle {
            if self.position >= end {
                self.position = start;
                for (_, t) in &mut self.tracks {
                    t.seek(start, false)
                }
            }
        } else if self.position >= self.end {
            return None;
        }
        let mut out = [0.; 2];
        let mut inputs = [[0.; 2]; MAX_TRACKS];
        let mut levels = [0.; MAX_TRACKS];
        for &(idx, r, release) in &self.graph {
            let (i, t) = &mut self.tracks[idx];
            if !self.clock.constant() && self.position.is_multiple_of(32) {
                let beat = self.clock.beat(self.position as f64 / self.rate);
                // The tap must reach the earlier beat even across a tempo jump.
                t.echo = (self.rate * self.clock.span(beat - 0.75, beat)) as usize;
                if let Some(e) = t.strip.as_ref().and_then(|s| s.cfg.echo) {
                    let beats = e.beats as f64;
                    t.bpm = (60. * beats / self.clock.span(beat - beats, beat)) as f32;
                }
            }
            if !t.audible && t.gain.left == 0 {
                continue;
            }
            let mut x = t.frame(self.position, self.rate, inputs[idx]);
            if let Some(j) = r.duck {
                let g = duck(&mut self.env[idx], levels[j], release, r.amount);
                x = x.map(|v| v * g);
            }
            levels[idx] = x[0].abs().max(x[1].abs());
            self.peaks[*i] = self.peaks[*i].max(x[0].abs()).max(x[1].abs());
            for (k, (dest, mut g)) in r.sends.into_iter().enumerate() {
                if dest.is_some()
                    && let Some(m) = &t.motion
                    && let Some(value) = m.lanes.read(
                        [AutomationTarget::SendA, AutomationTarget::SendB][k],
                        self.clock.beat(self.position as f64 / self.rate) as f32,
                    )
                {
                    g = value;
                }
                if let Some(j) = dest {
                    inputs[j][0] += x[0] * g;
                    inputs[j][1] += x[1] * g;
                }
            }
            let dest = if let Some(j) = r.output {
                &mut inputs[j]
            } else {
                &mut out
            };
            dest[0] += x[0];
            dest[1] += x[1];
        }
        self.position += 1;
        if self.dry {
            return Some(out);
        }
        let [master] = self.master.next();
        if let Some(s) = &mut self.strip {
            let x = s.before(out.map(|v| v * master));
            return Some(
                s.after(
                    x,
                    1.,
                    1.,
                    self.clock
                        .bpm_at(self.clock.beat(self.position as f64 / self.rate))
                        as f32,
                ),
            );
        }
        Some(out.map(|s| {
            let v = s * master;
            if v.abs() <= 0.85 {
                v
            } else {
                v.signum() * (0.85 + 0.15 * ((v.abs() - 0.85) / 0.15).tanh())
            }
        }))
    }
}
