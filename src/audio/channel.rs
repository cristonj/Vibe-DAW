use super::*;
/// An interval overlaps an earlier clip iff its start is before the
/// farthest end so far. Only the next start can be the first later overlap.
fn overlaps(t: &Track) -> Vec<bool> {
    let mut intervals: Vec<_> = t
        .clips
        .iter()
        .enumerate()
        .filter(|(_, c)| c.sample.is_some() && !c.muted)
        .map(|(i, c)| (c.start, c.end(), i))
        .collect();
    if intervals.len() < 2 {
        return Vec::new();
    }
    intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut result = vec![false; t.clips.len()];
    let mut far = f32::NEG_INFINITY;
    for (j, &(start, end, i)) in intervals.iter().enumerate() {
        result[i] = start < far || intervals.get(j + 1).is_some_and(|next| next.0 < end);
        far = far.max(end);
    }
    result
}
impl Channel {
    pub(super) fn score(
        t: &Track,
        p: &Project,
        sr: u32,
        clock: Clock,
        mut drafts: Option<&mut drafts::Drafts>,
    ) -> Vec<Event> {
        if let Some(d) = &mut drafts {
            d.retain_clips(t);
        }
        if t.disabled {
            return vec![];
        }
        if let Some(frozen) = &t.frozen {
            let make = |start_frame: u64, sample_index: usize| {
                let sample = p.samples[sample_index].clone();
                let start = (start_frame as f64 * sr as f64 / sample.rate as f64).round() as u64;
                let len =
                    (sample.frames.len() as f64 * sr as f64 / sample.rate as f64).ceil() as u64;
                let end = start + len;
                let mut r = Recording::new(sample, &Clip::new("", 0., 1.));
                r.raw = true;
                r.tune(sr, 1.);
                Event {
                    performance: None,
                    touch: None,
                    midi: None,
                    beat: 0.,
                    start,
                    end,
                    pitch: 0,
                    hz: 0.,
                    velocity: 1.,
                    recording: Some(Box::new(r)),
                    through: end,
                }
            };
            if frozen.spans.is_empty() {
                return vec![make(0, frozen.sample)];
            }
            let mut events: Vec<_> = frozen
                .spans
                .iter()
                .map(|span| make(span.start, span.sample))
                .collect();
            events.sort_by_key(|e| e.start);
            return events;
        }
        static FREQUENCIES: std::sync::OnceLock<[f32; 128]> = std::sync::OnceLock::new();
        let hz = FREQUENCIES.get_or_init(|| {
            std::array::from_fn(|pitch| 440. * 2f32.powf((pitch as f32 - 69.) / 12.))
        });
        let mut events = Vec::with_capacity(
            t.clips
                .iter()
                .map(|c| c.notes.len() + usize::from(c.sample.is_some()))
                .sum(),
        );
        let frame = |beat: f32| (clock.seconds(beat as f64) * sr as f64).round() as u64;
        let instrument = t.inserts.iter().any(|s| s.instrument && !s.bypass);
        let overlaps = if t.sound == Sound::Audio {
            overlaps(t)
        } else {
            Vec::new()
        };
        for (clip_index, c) in t.clips.iter().enumerate().filter(|(_, c)| !c.muted) {
            if let Some(i) = c.sample {
                let sample = p.samples[i].clone();
                let mut recording = match &mut drafts {
                    Some(drafts) => drafts.recording(&sample, c, &clock),
                    None => {
                        Recording::prepared(crate::dsp::stretch::prepared(&sample, c, &clock), c)
                    }
                };
                recording.tune(sr, 1.);
                recording.equal = overlaps.get(clip_index).copied().unwrap_or(false);
                events.push(Event {
                    performance: None,
                    touch: None,
                    midi: None,
                    beat: c.start,
                    start: frame(c.start),
                    end: frame(c.end()),
                    pitch: 0,
                    hz: 0.,
                    velocity: 1.,
                    recording: Some(Box::new(recording)),
                    through: 0,
                });
            }
            let index = performance::Index::new(c);
            if instrument {
                rack::controls(&mut events, c, &index, &frame);
            }
            if c.notes.is_empty() {
                continue;
            }
            for n in &c.notes {
                let swing = if swung(n.start) {
                    t.swing.unwrap_or(p.swing) * 0.12
                } else {
                    0.
                };
                let start = frame(c.start + n.start + swing);
                let duration = index.duration(c, n);
                let dur = if t.sound == Sound::Drums && t.sampler.is_none() {
                    sr as u64
                } else if clock.constant() {
                    frame(duration)
                } else {
                    frame(c.start + n.start + swing + duration).saturating_sub(start)
                };
                let end = (start + dur).min(frame(c.end()));
                if start >= end {
                    continue;
                }
                let mut event = Event {
                    performance: None,
                    touch: None,
                    midi: None,
                    beat: c.start + n.start + swing,
                    start,
                    end,
                    pitch: n.pitch,
                    hz: hz[n.pitch as usize],
                    velocity: n.velocity,
                    recording: None,
                    through: 0,
                };
                if instrument {
                    if let Some(key) = t
                        .keyswitches
                        .iter()
                        .find(|k| k.articulation == n.expression.articulation)
                    {
                        events.push(Event {
                            start: start.saturating_sub(1),
                            end: end + 1,
                            pitch: key.pitch,
                            beat: event.beat,
                            velocity: 1.,
                            hz: 0.,
                            performance: None,
                            touch: None,
                            midi: None,
                            recording: None,
                            through: 0,
                        });
                    }
                    event.touch = index.touch(n);
                } else {
                    performance::Performance::compile(&mut event, t, p, c, &index, n, sr, &clock)
                }
                events.push(event)
            }
        }
        if t.sound == Sound::Drums {
            // A closed hat chokes an open one even when playback starts after
            // the choke. Resolve it when compiling events, not on every seek.
            events.sort_by_key(|e| (e.start, e.pitch == 42));
            let mut close = u64::MAX;
            for event in events.iter_mut().rev() {
                match event.pitch {
                    42 => close = event.start,
                    46 => event.end = event.end.min(close),
                    _ => {}
                }
            }
            events.retain(|e| e.end > e.start);
        } else {
            events.sort_by_key(|e| e.start);
        }
        // Index the latest end reached by each prefix. Seeking across 100k
        // expired events can stop as soon as an entire prefix is silent.
        let mut end = 0;
        for e in &mut events {
            end = end.max(e.end);
            e.through = end;
        }
        events
    }
    pub(super) fn new(
        t: &Track,
        p: &Project,
        sr: u32,
        clock: Clock,
        audible: bool,
        drafts: Option<&mut drafts::Drafts>,
    ) -> Self {
        let events = Self::score(t, p, sr, clock.clone(), drafts);
        let mut channel = Self {
            strip: None,
            bpm: clock.bpm_at(0.) as f32,
            pre_fader: false,
            frozen: false,
            events,
            cursor: 0,
            active: Vec::with_capacity(128),
            next_frame: 0,
            next_source: 0,
            rate: sr as f64,
            splice: vec![[0.; 2]; (sr / 250).max(1) as usize],
            fade: 0,
            gain: Gain::new([0.; 2]),
            motion: None,
            rack: rack::Rack::prepare(t, p, sr, clock.clone()),
            audible,
            sound: t.sound,
            filter: [0.; 2],
            fx: Gain::new([0.; 4]),
            buffer: vec![],
            index: 0,
            valid: 0,
            echo: (sr as f64 * 45. / clock.bpm_at(0.)) as usize,
            early: (sr as f32 * 0.037) as usize,
            late: (sr as f32 * 0.073) as usize,
        };
        channel.mix(&mut Mix::prepare(t, sr, clock.clone(), audible, None), sr);
        channel.gain = Gain::new(channel.gain.target);
        channel.fx = Gain::new(channel.fx.target);
        channel.locate_motion(0);
        channel
    }
    pub(super) fn mix(&mut self, m: &mut Mix, sr: u32) {
        strip::install(&mut self.strip, &mut m.strip);
        self.frozen = m.frozen;
        self.sound = m.sound;
        self.audible = m.audible;
        // Retired curves follow the edit back to the compiler for drop.
        std::mem::swap(&mut self.motion, &mut m.motion);
        let (gain, fx) = match &mut self.motion {
            Some(motion) => motion.live_target(self.next_frame, sr),
            None => m.levels,
        };
        self.gain.set(gain, sr);
        self.fx.set(fx, sr);
        if !m.buffer.is_empty() && self.buffer.is_empty() {
            std::mem::swap(&mut self.buffer, &mut m.buffer);
            self.index = 0;
            self.valid = 0;
        }
    }
    pub(super) fn locate_motion(&mut self, f: u64) {
        if let Some(motion) = &mut self.motion {
            let (gain, fx) = motion.locate(f, self.rate as u32);
            self.gain = Gain::new(gain);
            self.fx = Gain::new(fx);
        }
    }
    pub(super) fn seek(&mut self, f: u64, clear: bool) {
        self.locate_motion(f);
        self.seek_events(f, clear)
    }
    pub(super) fn seek_events(&mut self, f: u64, clear: bool) {
        if let Some(rack) = &mut self.rack {
            rack.reset();
        }
        self.active.clear();
        self.next_frame = f;
        self.next_source = f;
        self.fade = 0;
        self.cursor = self.events.partition_point(|e| e.start <= f);
        for (i, e) in self.events[..self.cursor].iter().enumerate().rev() {
            if e.through <= f {
                break;
            }
            if e.end > f {
                self.active.push(Voice {
                    event: i,
                    offset: 0,
                });
                if self.active.len() == 128 {
                    break;
                }
            }
        }
        self.active.reverse();
        if clear {
            if let Some(strip) = &mut self.strip {
                strip.reset();
            }
            if let Some(rack) = &mut self.rack {
                rack.flush();
            }
            self.filter = [0.; 2];
            self.valid = 0;
            self.index = 0;
        }
    }
    /// `refined` replaces drafts with the same recordings, rendered further.
    pub(super) fn install_score(
        &mut self,
        events: &mut Vec<Event>,
        position: u64,
        waking: bool,
        refined: bool,
    ) {
        if refined && !waking && events.len() == self.events.len() {
            // A rack may already have consumed several frames of input. Blend
            // at the next source frame without resetting voices or plug-ins.
            if self.audible
                && self.fade != self.splice.len()
                && self
                    .active
                    .iter()
                    .any(|v| self.events[v.event].recording != events[v.event].recording)
            {
                for (n, out) in self.splice.iter_mut().enumerate() {
                    *out = Self::voices(
                        &self.events,
                        &self.active,
                        self.next_source + n as u64,
                        self.rate,
                        self.sound,
                    );
                }
                self.fade = self.splice.len();
            }
            std::mem::swap(events, &mut self.events);
            return;
        }
        if self.rack.is_some() {
            // A plug-in may already have consumed the next input quantum.
            // Its active voices do not describe the frame at the playhead.
            std::mem::swap(events, &mut self.events);
            self.seek_events(position, waking);
            return;
        }
        let time = self.next_frame;
        let pending_splice = self.fade != 0 && self.fade == self.splice.len();
        let mut active = [Voice::default(); 128];
        let previous = &mut active[..self.active.len()];
        previous.copy_from_slice(&self.active);
        std::mem::swap(events, &mut self.events);
        self.seek_events(position, waking);
        if waking || !self.audible {
            return;
        }
        let mut changed = self.active.len() != previous.len();
        for voice in &mut self.active {
            let new = &self.events[voice.event];
            let prior = previous.iter().find(|old| {
                let e = &events[old.event];
                e.end > time
                    && e.beat == new.beat
                    && e.pitch == new.pitch
                    && match (&e.recording, &new.recording) {
                        (None, None) => true,
                        (Some(a), Some(b)) => Arc::ptr_eq(&a.sample, &b.sample),
                        _ => false,
                    }
            });
            if let Some(old) = prior {
                let e = &events[old.event];
                voice.offset = old.age(e, time) as i64 - (position - new.start) as i64;
                changed |= e.performance.is_some()
                    || new.performance.is_some()
                    || e.velocity != new.velocity
                    || e.end - time != new.end - position
                    || e.recording != new.recording;
            } else {
                changed = true;
            }
        }
        if pending_splice {
            // Edits can arrive faster than the device drains blocks. The
            // outgoing waveform is still the one before the first edit.
            self.fade = self.splice.len();
        } else if changed {
            // Cache only the short outgoing tail. The old event list and any
            // large recordings can go straight back to the compiler for drop.
            for (n, out) in self.splice.iter_mut().enumerate() {
                *out = Self::voices(events, previous, time + n as u64, self.rate, self.sound);
            }
            self.fade = self.splice.len();
        }
    }
    pub(super) fn voices(
        events: &[Event],
        active: &[Voice],
        f: u64,
        sr: f64,
        sound: Sound,
    ) -> Frame {
        let mut mix = [0.; 2];
        for &voice in active {
            let e = &events[voice.event];
            if f >= e.end {
                continue;
            }
            let age = voice.age(e, f);
            let time = age as f64 / sr;
            let remaining = ((e.end - f) as f64 / sr) as f32;
            let pair = if let Some(perf) = &e.performance {
                perf.frame(e, sound, age, time, remaining)
            } else if let Some(source) = &e.recording {
                source.frame(time, remaining)
            } else {
                let signal = if sound == Sound::Drums {
                    drum(e.pitch, time as f32, age as u32) * (remaining * 500.).min(1.)
                } else {
                    synth(
                        sound,
                        (time * e.hz as f64).fract() as f32,
                        time as f32,
                        remaining,
                    )
                };
                [signal * e.velocity; 2]
            };
            mix[0] += pair[0];
            mix[1] += pair[1];
        }
        mix
    }
    /// Drops events that ended by this frame, for a score that never stops growing.
    pub(super) fn forget(&mut self, f: u64) {
        if self.events.iter().all(|e| e.end > f) {
            return;
        }
        let mut place = Vec::with_capacity(self.events.len());
        let mut kept = 0;
        for e in &self.events {
            place.push(kept);
            kept += usize::from(e.end > f);
        }
        self.cursor = place.get(self.cursor).copied().unwrap_or(kept);
        self.active.retain_mut(|v| {
            let alive = self.events[v.event].end > f;
            v.event = place[v.event];
            alive
        });
        self.events.retain(|e| e.end > f);
    }
    pub(super) fn source(&mut self, f: u64, sr: f64) -> Frame {
        self.next_source = f + 1;
        self.active.retain(|v| self.events[v.event].end > f);
        while self.events.get(self.cursor).is_some_and(|e| e.start <= f) {
            if self.active.len() == 128 {
                self.active.swap_remove(0);
            }
            self.active.push(Voice {
                event: self.cursor,
                offset: 0,
            });
            self.cursor += 1;
        }
        let mut mix = Self::voices(&self.events, &self.active, f, sr, self.sound);
        if self.fade > 0 {
            let i = self.splice.len() - self.fade;
            let t = i as f32 / self.splice.len() as f32;
            let old = self.splice[i];
            mix = std::array::from_fn(|k| old[k] + (mix[k] - old[k]) * t);
            self.fade -= 1;
        }
        mix
    }
    pub(super) fn frame(&mut self, f: u64, sr: f64, input: Frame) -> Frame {
        self.next_frame = f + 1;
        let mut mix = if self.rack.is_some() {
            self.plugin_frame(f, sr, input)
        } else {
            let source = self.source(f, sr);
            [source[0] + input[0], source[1] + input[1]]
        };
        if let Some(motion) = &mut self.motion
            && f >= motion.next
        {
            motion.advance(f, sr as u32, &mut self.gain, &mut self.fx);
        }
        if self.frozen {
            if self.pre_fader {
                return mix;
            }
            let gain = self.gain.next();
            return [mix[0] * gain[0], mix[1] * gain[1]];
        }
        let [alpha, drive, mut delay, mut space] = self.fx.next();
        let amounts = (delay, space);
        if let Some(s) = &mut self.strip {
            if let Some(m) = &self.motion
                && f.is_multiple_of(32)
            {
                s.automate(&m.lanes, m.clock.beat(f as f64 / sr) as f32)
            }
            mix = s.before(mix);
            if s.cfg.echo.is_some() {
                delay = 0.
            }
            if s.cfg.reverb.is_some() {
                space = 0.
            }
        }
        let len = if delay == 0. && space == 0. {
            self.valid = 0;
            self.index = 0;
            0
        } else {
            self.buffer.len()
        };
        let mut wet = [0.; 2];
        for k in 0..2 {
            self.filter[k] += alpha * (mix[k] - self.filter[k]);
            mix[k] = self.filter[k];
            if drive > 0. {
                mix[k] = (mix[k] * (1. + drive * 5.)).tanh() / (1. + drive)
            }
            if len > 0 {
                let tap = |n: usize, ch: usize| {
                    if self.valid < n {
                        return 0.;
                    }
                    let pos = if self.index >= n {
                        self.index - n
                    } else {
                        self.index + len - n
                    };
                    self.buffer[pos][ch]
                };
                if delay > 0. {
                    wet[k] += delay * tap(self.echo, 1 - k)
                }
                if space > 0. {
                    wet[k] += space * (0.45 * tap(self.early, k) + 0.48 * tap(self.late, 1 - k))
                }
            }
        }
        if len > 0 {
            self.buffer[self.index] = [mix[0] + 0.42 * wet[0], mix[1] + 0.42 * wet[1]];
            self.index += 1;
            if self.index == len {
                self.index = 0;
            }
            self.valid = (self.valid + 1).min(len);
        }
        if let Some(s) = &mut self.strip {
            mix = s.after(
                [mix[0] + wet[0], mix[1] + wet[1]],
                amounts.0,
                amounts.1,
                self.bpm,
            );
            wet = [0.; 2];
        }
        if self.pre_fader {
            return [mix[0] + wet[0], mix[1] + wet[1]];
        }
        let gain = self.gain.next();
        [(mix[0] + wet[0]) * gain[0], (mix[1] + wet[1]) * gain[1]]
    }
}

#[test]
fn unsorted_audio_overlaps_ignore_contacts_and_muted_clips() {
    let mut t = Track::new("takes", Sound::Audio);
    for (start, length, muted) in [
        (2., 1., false),
        (4., 1., false),
        (1., 3., false),
        (3., 0.5, false),
        (0., 6., true),
    ] {
        let mut c = Clip::new("take", start, length);
        c.sample = Some(0);
        c.muted = muted;
        t.clips.push(c);
    }
    assert_eq!(overlaps(&t), [true, false, true, true, false]);
}
