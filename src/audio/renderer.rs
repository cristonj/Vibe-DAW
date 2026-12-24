use super::*;
impl Renderer {
    pub fn new(p: &Project, sr: u32, live: bool) -> Self {
        Self::prepare(p, sr, live, None)
    }
    pub(super) fn prepare(
        p: &Project,
        sr: u32,
        live: bool,
        mut drafts: Option<&mut drafts::Drafts>,
    ) -> Self {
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
                    if let Some(drafts) = &mut drafts {
                        drafts.track = i;
                    }
                    let drafts = drafts.as_deref_mut();
                    (i, Channel::new(t, p, sr, clock.clone(), audible, drafts))
                }),
        );
        let frame = |beat: f32| (clock.seconds(beat as f64) * sr as f64).round() as u64;
        let tail = live::tail(p, sr);
        let mut graph = graph(p, sr);
        if !live {
            graph.retain(|&(i, ..)| active[i]);
        }
        let mut engine = Self {
            tracks,
            strip: strip::prepare(&p.master_fx, sr, false),
            direct: direct_mix(&graph),
            graph,
            env: [0.; MAX_TRACKS],
            dry: false,
            peaks: [[0.; 2]; MAX_TRACKS],
            over: 0.,
            inputs: Box::new([[0.; 2]; MAX_TRACKS]),
            levels: Box::new([0.; MAX_TRACKS]),
            tap: usize::MAX,
            tapped: [0.; 2],
            rate: sr as f64,
            clock: clock.clone(),
            position: 0,
            end: frame(p.beats()) + tail,
            cycle: (live && p.repeat).then(|| (frame(p.loop_start), frame(p.loop_end))),
            master: Gain::new([db(p.master_db)]),
            fade: automation::Motion::master(p, clock.clone()),
            ahead: vec![],
            ahead_from: 0,
            ahead_to: 0,
        };
        engine.include_releases();
        engine.locate_fade();
        engine
    }
    pub(super) fn include_releases(&mut self) {
        for (_, ch) in &self.tracks {
            if let Some(e) = ch.events.last() {
                self.end = self.end.max(e.through)
            }
        }
    }
    /// Take the master's level at the current position at once.
    fn locate_fade(&mut self) {
        if let Some(fade) = &mut self.fade {
            self.master = Gain::new(fade.locate_master(self.position, self.rate as u32));
        }
    }
    pub fn seek(&mut self, beat: f32) {
        self.env.fill(0.);
        self.position = (self.clock.seconds(beat as f64) * self.rate).round() as u64;
        if let Some(strip) = &mut self.strip {
            strip.reset();
        }
        for (_, t) in &mut self.tracks {
            t.seek(self.position, true)
        }
        self.locate_fade();
    }
    #[cfg(test)]
    pub fn refresh(&mut self, before: &Project, after: &Project) {
        let mut patch = live::Compiler::default().prepare(before, after, self.rate as u32);
        patch.apply(self);
    }
    #[cfg(test)]
    pub(crate) fn refresh_live(&mut self, before: &Project, after: &Project) {
        let mut compiler = live::Compiler::live(self.beat());
        compiler
            .prepare(before, after, self.rate as u32)
            .apply(self);
    }
    /// What the dynamics take off right now, on the followed track and the mix.
    pub(super) fn cut(&self) -> [[f32; 3]; 2] {
        let track = self
            .tracks
            .get(self.tap)
            .and_then(|(_, t)| t.strip.as_ref());
        [track, self.strip.as_ref()].map(|s| s.map_or([0.; 3], |s| s.reduction()))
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
        let mut used = [false; MAX_TRACKS];
        for &(i, ..) in &self.graph {
            used[i] = true;
        }
        self.ahead.resize_with(self.tracks.len(), Vec::new);
        self.ahead_from = self.position;
        self.ahead_to = self.position + frames;
        let (from, rate, clock) = (self.position, self.rate, &self.clock);
        let ready = |t: &Channel| (t.audible || t.gain.left > 0) && t.rack.is_none();
        let tracks = self.tracks.iter_mut().zip(&mut self.ahead).enumerate();
        let work = tracks
            .filter_map(|(i, ((_, t), buffer))| {
                buffer.clear();
                (used[i] && !fed[i] && ready(t)).then_some((t, buffer))
            })
            .collect();
        crate::parallel::map(work, |(t, buffer): (&mut Channel, &mut Vec<Frame>)| {
            buffer.extend((from..from + frames).map(|at| voice(t, at, rate, clock, [0.; 2])))
        });
    }
    /// `next` for work that is not live, on several cores.
    pub(super) fn next_offline(&mut self) -> Option<Frame> {
        // No parallel work for a single channel. Stream it directly.
        if self.graph.len() > 1 && self.position >= self.ahead_to {
            self.look_ahead()
        }
        self.next()
    }
    // Specialize once for direct-to-master songs. In that case there are no
    // send targets, detector levels or bus accumulators to clear per frame.
    fn mix<const ROUTED: bool>(&mut self) -> Frame {
        let mut out = [0.; 2];
        self.tapped = [0.; 2];
        if ROUTED {
            for &(idx, ..) in &self.graph {
                self.inputs[idx] = [0.; 2];
                self.levels[idx] = 0.;
            }
        }
        for &(idx, r, release) in &self.graph {
            let (i, t) = &mut self.tracks[idx];
            let ahead = self.ahead.get(idx);
            let known = ahead.and_then(|f| f.get((self.position - self.ahead_from) as usize));
            let mut x = if let Some(x) = known {
                *x
            } else if t.audible || t.gain.left > 0 {
                voice(
                    t,
                    self.position,
                    self.rate,
                    &self.clock,
                    if ROUTED { self.inputs[idx] } else { [0.; 2] },
                )
            } else {
                continue;
            };
            if !ROUTED {
                if idx == self.tap {
                    self.tapped = x;
                }
                raise(&mut self.peaks[*i], x);
                out[0] += x[0];
                out[1] += x[1];
                continue;
            }
            if let Some(j) = r.duck {
                let g = duck(&mut self.env[idx], self.levels[j], release, r.amount);
                x = x.map(|v| v * g);
            }
            if idx == self.tap {
                self.tapped = x;
            }
            self.levels[idx] = x[0].abs().max(x[1].abs());
            raise(&mut self.peaks[*i], x);
            for (k, (dest, mut g)) in r.sends.into_iter().enumerate() {
                if dest.is_some()
                    && let Some(m) = &t.motion
                    && let Some(value) = m.lanes.read(
                        AutomationTarget::send(k),
                        self.clock.beat(self.position as f64 / self.rate) as f32,
                    )
                {
                    g = value;
                }
                if let Some(j) = dest {
                    self.inputs[j][0] += x[0] * g;
                    self.inputs[j][1] += x[1] * g;
                }
            }
            let dest = if let Some(j) = r.output {
                &mut self.inputs[j]
            } else {
                &mut out
            };
            dest[0] += x[0];
            dest[1] += x[1];
        }
        out
    }
    pub fn next(&mut self) -> Option<Frame> {
        if let Some((start, end)) = self.cycle {
            if self.position >= end {
                self.position = start;
                for (_, t) in &mut self.tracks {
                    t.seek(start, false)
                }
                self.locate_fade();
            }
        } else if self.position >= self.end {
            return None;
        }
        let out = if self.direct {
            self.mix::<false>()
        } else {
            self.mix::<true>()
        };
        if let Some(fade) = &mut self.fade
            && self.position >= fade.next
        {
            fade.advance_master(self.position, self.rate as u32, &mut self.master);
        }
        self.position += 1;
        if self.dry {
            return Some(out);
        }
        let [master] = self.master.next();
        if let Some(s) = &mut self.strip {
            let x = s.before(out.map(|v| v * master));
            let beat = self.clock.beat(self.position as f64 / self.rate);
            let x = s.after(x, 1., 1., self.clock.bpm_at(beat) as f32);
            self.over = self.over.max(x[0].abs()).max(x[1].abs());
            return Some(x);
        }
        Some(out.map(|s| {
            let v = s * master;
            self.over = self.over.max(v.abs());
            if v.abs() <= 0.85 {
                v
            } else {
                v.signum() * (0.85 + 0.15 * ((v.abs() - 0.85) / 0.15).tanh())
            }
        }))
    }
}
/// Hold the highest level of each side.
pub(super) fn raise(peak: &mut Frame, x: Frame) {
    for (p, v) in peak.iter_mut().zip(x) {
        *p = p.max(v.abs());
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

#[test]
fn direct_and_routed_mixers_agree_on_every_sample() {
    let song = Project::demo();
    let mut a = Renderer::new(&song, 48000, true);
    let mut b = Renderer::new(&song, 48000, true);
    assert!(a.direct);
    b.direct = false;
    for _ in 0..24000 {
        assert_eq!(a.next(), b.next());
    }
    assert_eq!(a.peaks, b.peaks);
}
