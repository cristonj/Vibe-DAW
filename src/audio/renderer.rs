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
            ahead: vec![],
            ahead_from: 0,
            ahead_to: 0,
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
    /// Renders the next stretch of every track that depends on no other, side by side.
    /// Buses and plug-ins stay with `next`, which gives the same result either way.
    fn look_ahead(&mut self) {
        const STRETCH: u64 = 16_384;
        let frames = self.end.saturating_sub(self.position).min(STRETCH);
        let mut fed = [false; MAX_TRACKS];
        for (_, r, _) in &self.graph {
            let sends = r.sends.iter().filter_map(|(to, _)| *to);
            for i in r.output.into_iter().chain(sends) {
                fed[i] = true
            }
        }
        self.ahead.resize_with(self.tracks.len(), Vec::new);
        self.ahead_from = self.position;
        self.ahead_to = self.position + frames;
        let (from, rate, clock) = (self.position, self.rate, &self.clock);
        let ready = |t: &Channel| (t.audible || t.gain.left > 0) && t.rack.is_none();
        let graph = &self.graph;
        let tracks = self.tracks.iter_mut().zip(&mut self.ahead).enumerate();
        let work = tracks
            .filter_map(|(i, ((_, t), buffer))| {
                buffer.clear();
                let used = graph.iter().any(|(j, ..)| *j == i);
                (used && !fed[i] && ready(t)).then_some((t, buffer))
            })
            .collect();
        crate::parallel::map(work, |(t, buffer): (&mut Channel, &mut Vec<Frame>)| {
            buffer.extend((from..from + frames).map(|at| voice(t, at, rate, clock, [0.; 2])))
        });
    }
    /// `next` for work that is not live, on several cores.
    pub(super) fn next_offline(&mut self) -> Option<Frame> {
        if self.position >= self.ahead_to {
            self.look_ahead()
        }
        self.next()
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
            let ahead = self.ahead.get(idx);
            let known = ahead.and_then(|f| f.get((self.position - self.ahead_from) as usize));
            let mut x = if let Some(x) = known {
                *x
            } else if t.audible || t.gain.left > 0 {
                voice(t, self.position, self.rate, &self.clock, inputs[idx])
            } else {
                continue;
            };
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
/// One frame of a track after its own effects and fader.
fn voice(t: &mut Channel, position: u64, rate: f64, clock: &Clock, input: Frame) -> Frame {
    if !clock.constant() && position.is_multiple_of(32) {
        let beat = clock.beat(position as f64 / rate);
        // The tap must reach the earlier beat even across a tempo jump.
        t.echo = (rate * clock.span(beat - 0.75, beat)) as usize;
        if let Some(e) = t.strip.as_ref().and_then(|s| s.cfg.echo) {
            let beats = e.beats as f64;
            t.bpm = (60. * beats / clock.span(beat - beats, beat)) as f32;
        }
    }
    t.frame(position, rate, input)
}
