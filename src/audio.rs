//! Mix project tracks for live playback, previews, and offline exports.

use crate::{
    files::{self, Sample},
    model::*,
};
use anyhow::{Context, Result, bail, ensure};
use cpal::{
    FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    f32::consts::{FRAC_PI_4, TAU},
    io::{Cursor, Seek, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicU32, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
mod allocation_tests;
mod automation;
#[cfg(test)]
mod continuity_tests;
mod feedback;
mod live;
#[cfg(target_os = "macos")]
mod mac_timing;
mod rack;
#[cfg(target_os = "macos")]
use mac_timing::wait as audio_wait;
#[cfg(not(target_os = "macos"))]
use std::thread::sleep as audio_wait;
#[cfg(test)]
mod stress;
pub use feedback::Feedback;
use live::{Control, Mix};

type Frame = [f32; 2];
pub fn db(value: f32) -> f32 {
    if value <= -60. {
        0.
    } else {
        10f32.powf(value / 20.)
    }
}
fn noise(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x as f32 / (u32::MAX as f32 / 2.) - 1.
}
fn drum(n: u8, t: f32, frame: u32) -> f32 {
    let rand = noise(frame);
    let high = rand - noise(frame.wrapping_sub(1));
    match n {
        35 | 36 => {
            0.95 * (TAU * (49. * t + 2.7 * (1. - (-65. * t).exp()))).sin() * (-9. * t).exp()
                + rand * 0.2 * (-350. * t).exp()
        }
        38 | 40 => 0.6 * (rand + (TAU * 194. * t).sin() * (-12. * t).exp()) * (-17. * t).exp(),
        39 => {
            0.66 * high
                * (-16. * t).exp()
                * if t < 0.032 && (t * 100.) % 1.0 > 0.55 {
                    0.15
                } else {
                    1.
                }
        }
        42 | 44 => 0.44 * high * (-64. * t).exp(),
        46 | 49 | 51 | 55 | 57 => 0.35 * high * (-if n == 46 { 10. } else { 4. } * t).exp(),
        37 => 0.5 * (rand + (TAU * 1250. * t).sin()) * (-60. * t).exp(),
        _ => {
            0.7 * ((TAU * (90. + (n % 16) as f32 * 12.) * t + 2. * (1. - (-55. * t).exp())).sin()
                + 0.3 * rand)
                * (-13. * t).exp()
        }
    }
}
fn synth(sound: Sound, phase: f32, t: f32, remaining: f32) -> f32 {
    let x = phase * TAU;
    let (signal, attack, decay) = match sound {
        Sound::Keys => (
            (x + 1.24 * (2. * x).sin() * (-4. * t).exp()).sin() + 0.22 * (x * 2.004).sin(),
            0.008,
            1.4,
        ),
        Sound::Bass => (
            1.35 * x.sin() + 0.27 * (x * 2.).sin() + 0.12 * (x * 3.).sin(),
            0.005,
            0.42,
        ),
        Sound::Lead => (
            (1..=6)
                .map(|i| (x * i as f32).sin() / i as f32)
                .sum::<f32>(),
            0.018,
            0.48,
        ),
        Sound::Bell => (
            (x + 1.4 * (x * 2.71).sin() * (-3.1 * t).exp()).sin(),
            0.003,
            2.4,
        ),
        Sound::Pad => (
            0.52 * (x.sin() + (x * 1.004).sin() + (x * 0.997).sin()),
            0.25,
            0.16,
        ),
        Sound::Pluck => (
            (x.sin() + 0.5 * (x * 2.01).sin() + 0.26 * (x * 3.).sin()) * 1.2,
            0.002,
            3.6,
        ),
        _ => return 0.,
    };
    signal
        * 0.42
        * (-decay * t).exp()
        * (t / attack).min(1.)
        * (remaining / if sound == Sound::Pad { 0.24 } else { 0.028 }).min(1.)
}
#[derive(PartialEq)]
pub struct Recording {
    sample: Arc<Sample>,
    rate: f64,
    offset: f64,
    gain: f32,
    fade_in: f32,
    fade_out: f32,
    reverse: bool,
    repeat: bool,
}
impl Recording {
    pub fn new(sample: Arc<Sample>, c: &Clip) -> Self {
        let rate = sample.rate as f64;
        Self {
            sample,
            rate: rate * 2f64.powf(c.semitones as f64 / 12.),
            offset: c.offset as f64 * rate,
            gain: db(c.gain_db),
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            reverse: c.reverse,
            repeat: c.repeat,
        }
    }
    fn position(&self, time: f64) -> f64 {
        let pos = self.offset + time * self.rate;
        if self.repeat {
            pos % self.sample.frames.len() as f64
        } else {
            pos
        }
    }
    fn envelope(&self, time: f64, remaining: f32) -> f32 {
        self.gain
            * (time as f32 / self.fade_in.max(0.001)).min(1.)
            * (remaining / self.fade_out.max(0.002)).min(1.)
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
    fn frame(&self, time: f64, remaining: f32) -> Frame {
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
        std::array::from_fn(|k| (a[k] + (b[k] - a[k]) * frac) * g)
    }
}
struct Event {
    beat: f32,
    start: u64,
    end: u64,
    pitch: u8,
    hz: f32,
    velocity: f32,
    recording: Option<Box<Recording>>,
    through: u64,
}
// An exact 4 ms linear ramp suppresses clicks during live level changes.
// New and offline renders start at their requested level immediately.
struct Gain<const N: usize> {
    now: [f32; N],
    target: [f32; N],
    delta: [f32; N],
    left: u32,
}
impl<const N: usize> Gain<N> {
    fn new(now: [f32; N]) -> Self {
        Self {
            now,
            target: now,
            delta: [0.; N],
            left: 0,
        }
    }
    fn set(&mut self, target: [f32; N], rate: u32) {
        if self.target == target {
            return;
        }
        self.ramp(target, (rate / 250).max(1));
    }
    fn ramp(&mut self, target: [f32; N], frames: u32) {
        if self.left == 0 && self.now == target {
            return;
        }
        self.target = target;
        self.left = frames;
        self.delta = std::array::from_fn(|i| (target[i] - self.now[i]) / self.left as f32);
    }
    fn next(&mut self) -> [f32; N] {
        if self.left != 0 {
            self.left -= 1;
            if self.left == 0 {
                self.now = self.target;
            } else {
                for i in 0..N {
                    self.now[i] += self.delta[i];
                }
            }
        }
        self.now
    }
}
#[derive(Clone, Copy, Default)]
struct Voice {
    event: usize,
    // The timeline is beat-relative, a playing sample advances one source
    // frame at a time even when a tempo edit moves its timeline origin.
    offset: i64,
}
impl Voice {
    fn age(self, event: &Event, frame: u64) -> u64 {
        ((frame - event.start) as i64 + self.offset).max(0) as u64
    }
}
struct Channel {
    events: Vec<Event>,
    cursor: usize,
    active: Vec<Voice>,
    next_frame: u64,
    rate: f64,
    splice: Vec<Frame>,
    fade: usize,
    gain: Gain<2>,
    motion: Option<Box<automation::Motion>>,
    rack: Option<Box<rack::Rack>>,
    audible: bool,
    sound: Sound,
    filter: Frame,
    fx: Gain<4>,
    buffer: Vec<Frame>,
    index: usize,
    valid: usize,
    echo: usize,
    early: usize,
    late: usize,
}
fn swung(beat: f32) -> bool {
    let grid = (beat * 4.).round();
    grid as i32 % 2 == 1 && (grid - beat * 4.).abs() < 0.07
}
impl Channel {
    fn score(t: &Track, p: &Project, sr: u32, spb: f64) -> Vec<Event> {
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
        let frame = |beat: f32| (beat as f64 * spb).round() as u64;
        for c in t.clips.iter().filter(|c| !c.muted) {
            if let Some(i) = c.sample {
                let sample = p.samples[i].clone();
                let recording = Recording::new(sample, c);
                events.push(Event {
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
            for n in &c.notes {
                let swing = if swung(n.start) { p.swing * 0.12 } else { 0. };
                let start = frame(c.start + n.start + swing);
                let dur = if t.sound == Sound::Drums {
                    sr as u64
                } else {
                    frame(n.duration)
                };
                let end = (start + dur).min(frame(c.end()));
                if start >= end {
                    continue;
                }
                events.push(Event {
                    beat: c.start + n.start + swing,
                    start,
                    end,
                    pitch: n.pitch,
                    hz: hz[n.pitch as usize],
                    velocity: n.velocity,
                    recording: None,
                    through: 0,
                })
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
    fn new(t: &Track, p: &Project, sr: u32, spb: f64, audible: bool) -> Self {
        let events = Self::score(t, p, sr, spb);
        let mut channel = Self {
            events,
            cursor: 0,
            active: Vec::with_capacity(128),
            next_frame: 0,
            rate: sr as f64,
            splice: vec![[0.; 2]; (sr / 250).max(1) as usize],
            fade: 0,
            gain: Gain::new([0.; 2]),
            motion: None,
            rack: rack::Rack::prepare(t, p, sr, spb),
            audible,
            sound: t.sound,
            filter: [0.; 2],
            fx: Gain::new([0.; 4]),
            buffer: vec![],
            index: 0,
            valid: 0,
            echo: (spb * 0.75) as usize,
            early: (sr as f32 * 0.037) as usize,
            late: (sr as f32 * 0.073) as usize,
        };
        channel.mix(&mut Mix::prepare(t, sr, spb, audible, false), sr);
        channel.gain = Gain::new(channel.gain.target);
        channel.fx = Gain::new(channel.fx.target);
        channel.locate_motion(0);
        channel
    }
    fn mix(&mut self, m: &mut Mix, sr: u32) {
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
    fn locate_motion(&mut self, f: u64) {
        if let Some(motion) = &mut self.motion {
            let (gain, fx) = motion.locate(f, self.rate as u32);
            self.gain = Gain::new(gain);
            self.fx = Gain::new(fx);
        }
    }
    fn seek(&mut self, f: u64, clear: bool) {
        self.locate_motion(f);
        self.seek_events(f, clear)
    }
    fn seek_events(&mut self, f: u64, clear: bool) {
        if let Some(rack) = &mut self.rack {
            rack.reset();
        }
        self.active.clear();
        self.next_frame = f;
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
            self.filter = [0.; 2];
            self.valid = 0;
            self.index = 0;
        }
    }
    fn install_score(&mut self, events: &mut Vec<Event>, position: u64, waking: bool) {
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
                changed |= e.velocity != new.velocity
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
    fn voices(events: &[Event], active: &[Voice], f: u64, sr: f64, sound: Sound) -> Frame {
        let mut mix = [0.; 2];
        for &voice in active {
            let e = &events[voice.event];
            if f >= e.end {
                continue;
            }
            let age = voice.age(e, f);
            let time = age as f64 / sr;
            let remaining = ((e.end - f) as f64 / sr) as f32;
            let pair = if let Some(source) = &e.recording {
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
    fn source(&mut self, f: u64, sr: f64) -> Frame {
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
    fn frame(&mut self, f: u64, sr: f64, input: Frame) -> Frame {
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
        let [alpha, drive, delay, space] = self.fx.next();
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
        let gain = self.gain.next();
        [(mix[0] + wet[0]) * gain[0], (mix[1] + wet[1]) * gain[1]]
    }
}

fn audibility(p: &Project) -> [bool; MAX_TRACKS] {
    let solo = p.tracks.iter().any(|t| t.solo);
    let mut active = [false; MAX_TRACKS];
    for i in p.order().unwrap_or_default().into_iter().rev() {
        let t = &p.tracks[i];
        let r = t.routing;
        active[i] = !t.mute
            && (!solo
                || t.solo
                || r.sends
                    .into_iter()
                    .map(|s| s.0)
                    .chain([r.output])
                    .flatten()
                    .any(|j| active[j]));
    }
    for (i, t) in p.tracks.iter().enumerate() {
        active[i] |= t.bus && !t.mute;
    }
    active
}
fn graph(p: &Project, sr: u32) -> Vec<(usize, Routing, f32)> {
    p.order()
        .unwrap_or_default()
        .into_iter()
        .map(|i| {
            let r = p.tracks[i].routing;
            (i, r, (-1. / (sr as f32 * r.release)).exp())
        })
        .collect()
}
fn duck(env: &mut f32, peak: f32, release: f32, amount: f32) -> f32 {
    *env = peak.max(*env * release);
    1. - amount * (*env * 4.).min(1.)
}
pub struct Renderer {
    graph: Vec<(usize, Routing, f32)>,
    env: [f32; MAX_TRACKS],
    dry: bool,
    tracks: Vec<(usize, Channel)>,
    peaks: [f32; MAX_TRACKS],
    rate: f64,
    spb: f64,
    position: u64,
    end: u64,
    cycle: Option<(u64, u64)>,
    master: Gain<1>,
}
impl Renderer {
    pub fn new(p: &Project, sr: u32, live: bool) -> Self {
        let spb = sr as f64 * 60. / p.bpm as f64;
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
                    (i, Channel::new(t, p, sr, spb, audible))
                }),
        );
        let frame = |beat: f32| (beat as f64 * spb).round() as u64;
        let tail = if p.tracks.iter().any(live::needs_tail) {
            sr as u64 * 2
        } else {
            0
        };
        Self {
            tracks,
            graph: graph(p, sr),
            env: [0.; MAX_TRACKS],
            dry: false,
            peaks: [0.; MAX_TRACKS],
            rate: sr as f64,
            spb,
            position: 0,
            end: frame(p.beats()) + tail,
            cycle: (live && p.repeat).then(|| (frame(p.loop_start), frame(p.loop_end))),
            master: Gain::new([db(p.master_db)]),
        }
    }
    pub fn seek(&mut self, beat: f32) {
        self.env.fill(0.);
        self.position = (beat as f64 * self.spb).round() as u64;
        for (_, t) in &mut self.tracks {
            t.seek(self.position, true)
        }
    }
    #[cfg(test)]
    pub fn refresh(&mut self, before: &Project, after: &Project) {
        let mut patch = live::Compiler::default().prepare(before, after, self.rate as u32);
        patch.apply(self);
    }
    fn beat(&self) -> f32 {
        (self.position as f64 / self.spb) as f32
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
            for (dest, g) in r.sends {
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
const EXPORT_RATE: u32 = 48_000;
const PREVIEW_RATE: u32 = 24_000;
const MAX_PREVIEW_SECONDS: f32 = 12.;

fn wav<W: Write + Seek>(
    out: W,
    p: &Project,
    sr: u32,
    beat: f32,
    max: u64,
    mono: bool,
) -> Result<()> {
    let mut engine = Renderer::new(p, sr, false);
    engine.check_plugins()?;
    engine.seek(beat);
    ensure!(
        engine.position < engine.end,
        "Place the playhead inside the song"
    );
    let mut w = hound::WavWriter::new(
        out,
        hound::WavSpec {
            channels: if mono { 1 } else { 2 },
            sample_rate: sr,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for _ in 0..max {
        let Some([left, right]) = engine.next() else {
            break;
        };
        if mono {
            w.write_sample(((left + right) * 16383.5).round() as i16)?
        } else {
            w.write_sample((left * 32767.).round() as i16)?;
            w.write_sample((right * 32767.).round() as i16)?;
        }
    }
    engine.check_plugins()?;
    w.finalize()?;
    Ok(())
}
#[derive(Default, Clone)]
pub struct Stems {
    pub master: bool,
    pub normalize: bool,
    pub tail: f32,
    pub progress: Arc<AtomicU32>,
    pub cancel: Arc<AtomicBool>,
}
impl Stems {
    fn write_stem<W: Write + Seek>(
        &self,
        out: W,
        song: &Project,
        number: usize,
        total: usize,
    ) -> Result<()> {
        let mut writer = hound::WavWriter::new(
            out,
            hound::WavSpec {
                channels: 2,
                sample_rate: EXPORT_RATE,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )?;
        let mut peak = 0f32;
        let passes = if self.normalize { 2 } else { 1 };
        for pass in 0..passes {
            let mut engine = Renderer::new(song, EXPORT_RATE, false);
            engine.dry = !self.master;
            engine.end = (song.beats() as f64 * engine.spb).round() as u64
                + (self.tail.clamp(0., 10.) * EXPORT_RATE as f32).round() as u64;
            engine.check_plugins()?;
            while let Some(frame) = engine.next() {
                if engine.position % 1024 == 1 {
                    ensure!(!self.cancel.load(Relaxed), "Stem export cancelled");
                    let frac = engine.position as f64 / engine.end as f64;
                    self.progress.store(
                        (100. * (number as f64 + (pass as f64 + frac) / passes as f64)
                            / total as f64) as u32,
                        Relaxed,
                    );
                }
                for v in frame {
                    if pass + 1 < passes {
                        peak = peak.max(v.abs())
                    } else {
                        writer.write_sample(if peak > 0. { v / peak } else { v })?;
                    }
                }
            }
            engine.check_plugins()?;
        }
        writer.finalize()?;
        Ok(())
    }

    /// Solo each populated track in turn, retaining its bus routing.

    pub fn export(&self, p: &Project, folder: &Path) -> Result<String> {
        let mut song = p.clone();
        let total = p.tracks.iter().filter(|t| !t.clips.is_empty()).count();
        ensure!(total > 0, "No clips to export");
        for (number, (i, t)) in p
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.clips.is_empty())
            .enumerate()
        {
            for (j, ch) in song.tracks.iter_mut().enumerate() {
                ch.solo = i == j;
                ch.mute = i != j && !ch.bus;
            }
            let name = t
                .name
                .replace(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c), "_");
            let path = folder.join(format!("{:02} {name}.wav", i + 1));
            files::atomic(&path, |f| {
                self.write_stem(std::io::BufWriter::new(f), &song, number, total)
            })?;
        }
        Ok(format!("Exported {total} stems to {}", folder.display()))
    }
}
pub fn export(p: &Project, path: &Path) -> Result<()> {
    files::atomic(path, |f| {
        wav(
            std::io::BufWriter::new(f),
            p,
            EXPORT_RATE,
            0.,
            u64::MAX,
            false,
        )
    })
}
pub fn preview_seconds(p: &Project, beat: f32) -> f32 {
    ((p.beats() - beat) * 60. / p.bpm).clamp(0., MAX_PREVIEW_SECONDS)
}
/// Encode a bounded mono WAV starting at the playhead.
pub fn preview(p: &Project, beat: f32) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(vec![]);
    let frames = (preview_seconds(p, beat) * PREVIEW_RATE as f32).floor() as u64;
    ensure!(
        frames > 0,
        "Move the playhead inside the arrangement to attach audio"
    );
    wav(&mut bytes, p, PREVIEW_RATE, beat, frames, true)?;
    Ok(bytes.into_inner())
}

// Synthesis and project swaps stay off the device callback. A short bounded queue
// absorbs scheduler jitter. Transport changes invalidate already queued blocks.
const BLOCK: usize = 256;
#[test]
fn routing_and_stems() {
    let mut p = Project::default();
    let mut t = Track::new("Tone", Sound::Keys);
    let mut c = Clip::new("A", 0., 1.);
    c.notes.push(Note::new(60, 0., 0.5, 1.));
    t.clips.push(c);
    p.tracks.push(t.clone());
    let mut old = serde_json::to_value(&p).unwrap();
    let row = old["tracks"][0].as_object_mut().unwrap();
    row.remove("routing");
    row.remove("bus");
    assert_eq!(serde_json::from_value::<Project>(old).unwrap(), p);
    let mut bus = Track::new("Bus", Sound::Audio);
    bus.bus = true;
    t.routing.output = Some(0);
    p.tracks = vec![bus, t.clone(), t];
    assert_eq!(p.order().unwrap(), [1, 2, 0]);
    p.tracks[1].routing.duck = Some(0);
    assert!(p.order().is_none());
    p.tracks[1].routing.duck = None;
    let mut env = 0.;
    assert!(duck(&mut env, 1., 0.9, 0.8) < 0.3);
    assert!(duck(&mut env, 0., 0.9, 0.8) < 1.);
    let dir = tempfile::tempdir().unwrap();
    Stems {
        tail: 0.5,
        ..Default::default()
    }
    .export(&p, dir.path())
    .unwrap();
    assert_eq!(dir.path().read_dir().unwrap().count(), 2);
    for entry in dir.path().read_dir().unwrap() {
        let w = hound::WavReader::open(entry.unwrap().path()).unwrap();
        assert_eq!(
            w.duration(),
            (p.beats() as f64 * 48000. * 60. / p.bpm as f64).round() as u32 + 24000
        );
    }
}
fn queue_capacity(rate: u32) -> usize {
    // A delayed device can return several periods at once. Storage for that
    // backlog is separate from the lead used to budget live edit latency.
    (rate as usize).div_ceil(4 * BLOCK).max(8)
}
fn max_render_lead(rate: u32) -> usize {
    (rate as usize).div_ceil(8 * BLOCK).max(8)
}
fn queue_target(rate: u32, period: u32) -> usize {
    // A late callback may be followed immediately by all the periods it
    // missed. Budget a full device request *plus* 25 ms of scheduling slack,
    // rounding only once. At 48 kHz a 480-frame callback needs 7 blocks.
    let slack = (rate as usize).div_ceil(40);
    slack
        .saturating_add(period as usize)
        .div_ceil(BLOCK)
        .clamp(3, queue_capacity(rate))
}
struct Block {
    frames: [Frame; BLOCK],
    generation: u32,
    epoch: u32,
    beat: f32,
    peak: f32,
    levels: [f32; MAX_TRACKS],
    finished: bool,
}
struct Meter {
    feedback: feedback::Trigger,
    clock: Instant,
    started_ns: AtomicU64,
    started_generation: AtomicU32,
    levels: [AtomicU32; MAX_TRACKS],
    generation: AtomicU32,
    beat: AtomicU32,
    peak: AtomicU32,
    epoch: AtomicU32,
    ended: AtomicU32,
    failed: AtomicBool,
    missing: AtomicU32,
    #[cfg(test)]
    applied: AtomicU32,
    #[cfg(test)]
    first_gap: AtomicU32,
    #[cfg(test)]
    played_frames: AtomicU32,
    period: AtomicU32,
}
impl Default for Meter {
    fn default() -> Self {
        Self {
            feedback: feedback::Trigger::new(48_000),
            clock: Instant::now(),
            started_ns: 0.into(),
            started_generation: u32::MAX.into(),
            levels: std::array::from_fn(|_| 0.into()),
            generation: 0.into(),
            beat: 0.into(),
            peak: 0.into(),
            epoch: 0.into(),
            ended: u32::MAX.into(),
            failed: false.into(),
            missing: 0.into(),
            #[cfg(test)]
            applied: 0.into(),
            #[cfg(test)]
            first_gap: u32::MAX.into(),
            #[cfg(test)]
            played_frames: 0.into(),
            period: 0.into(),
        }
    }
}
struct Command {
    project: Project,
    beat: f32,
    generation: u32,
    epoch: u32,
    playing: bool,
    jump: bool,
}
pub struct Player {
    _stream: cpal::Stream,
    tx: Control,
    meter: Arc<Meter>,
}
/// A one-shot timestamp for aligning the first input frame with real playback.
/// Scheduled commands can be early by multiple driver periods while priming.
pub(crate) struct PlaybackStart {
    meter: Arc<Meter>,
    generation: u32,
}
impl PlaybackStart {
    pub(crate) fn time(&self) -> Option<Instant> {
        let m = &self.meter;
        (m.started_generation.load(Acquire) == self.generation)
            .then(|| m.clock + Duration::from_nanos(m.started_ns.load(Relaxed)))
    }
}
impl Player {
    pub(crate) fn next_playback(&self) -> PlaybackStart {
        PlaybackStart {
            meter: self.meter.clone(),
            generation: self.meter.generation.load(Relaxed).wrapping_add(1),
        }
    }
    pub fn open() -> Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .context("No audio output found")?;
        let cfg = device.default_output_config()?;
        let rate = cfg.sample_rate().0;
        let meter = Arc::new(Meter {
            feedback: feedback::Trigger::new(rate),
            ..Default::default()
        });
        let capacity = queue_capacity(rate);
        let (send, recv) = rtrb::RingBuffer::new(capacity);
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &cfg.config(), recv, meter.clone()),
            SampleFormat::I16 => stream::<i16>(&device, &cfg.config(), recv, meter.clone()),
            SampleFormat::U16 => stream::<u16>(&device, &cfg.config(), recv, meter.clone()),
            SampleFormat::I32 => stream::<i32>(&device, &cfg.config(), recv, meter.clone()),
            _ => bail!("Unsupported audio device format"),
        }?;
        stream.play()?;
        let (tx, _worker) = live::launch(send, rate, meter.clone())?;
        Ok(Self {
            _stream: stream,
            tx,
            meter,
        })
    }
    pub fn feedback(&self, sound: Feedback, volume: f32) {
        self.meter.feedback.fire(sound, volume);
    }
    pub fn update(&self, p: &Project, beat: f32, playing: bool) {
        let m = &self.meter;
        let generation = m.generation.fetch_add(1, Relaxed) + 1;
        let epoch = m.epoch.fetch_add(1, Relaxed).wrapping_add(1);
        m.missing.store(0, Relaxed);
        m.beat.store(beat.to_bits(), Relaxed);
        m.peak.store(0, Relaxed);
        let _ = self.tx.send(Command {
            project: if playing {
                p.clone()
            } else {
                Project::default()
            },
            jump: true,
            epoch,
            beat,
            playing,
            generation,
        });
    }
    pub fn refresh(&self, project: &Project, beat: f32, jump: bool) {
        let epoch = if jump {
            let epoch = self.meter.epoch.fetch_add(1, Relaxed).wrapping_add(1);
            self.meter.beat.store(beat.to_bits(), Relaxed);
            epoch
        } else {
            self.meter.epoch.load(Relaxed)
        };
        let _ = self.tx.send(Command {
            epoch,
            project: project.clone(),
            jump,
            beat,
            generation: self.meter.generation.load(Relaxed),
            playing: true,
        });
    }
    pub fn missed_frames(&self) -> u32 {
        self.meter.missing.load(Relaxed)
    }
    pub fn levels(&self) -> [f32; MAX_TRACKS] {
        std::array::from_fn(|i| f32::from_bits(self.meter.levels[i].load(Relaxed)))
    }
    pub fn status(&self) -> (f32, f32, bool, bool) {
        let m = &self.meter;
        (
            f32::from_bits(m.beat.load(Relaxed)),
            f32::from_bits(m.peak.load(Relaxed)),
            m.ended.load(Relaxed) == m.epoch.load(Relaxed),
            m.failed.load(Relaxed),
        )
    }
}
fn stream<T: SizedSample + FromSample<f32> + 'static>(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    rx: rtrb::Consumer<Block>,
    meter: Arc<Meter>,
) -> Result<cpal::Stream> {
    let channels = cfg.channels as usize;
    let fail = meter.clone();
    let mut fill = timed_device_writer(channels, rx, meter);
    Ok(device.build_output_stream(
        cfg,
        move |buf: &mut [T], info| fill(buf, Some(info)),
        move |_| fail.failed.store(true, Relaxed),
        None,
    )?)
}
#[cfg(test)]
fn device_writer<T: SizedSample + FromSample<f32>>(
    channels: usize,
    rx: rtrb::Consumer<Block>,
    meter: Arc<Meter>,
) -> impl FnMut(&mut [T]) {
    let mut fill = timed_device_writer(channels, rx, meter);
    move |buf| fill(buf, None)
}
fn timed_device_writer<T: SizedSample + FromSample<f32>>(
    channels: usize,
    mut rx: rtrb::Consumer<Block>,
    meter: Arc<Meter>,
) -> impl FnMut(&mut [T], Option<&cpal::OutputCallbackInfo>) {
    let mut playing = None;
    let mut current = None::<Block>;
    let mut index = 0;
    let mut clicks = feedback::Monitor::new(&meter.feedback);
    move |buf: &mut [T], info| {
        clicks.begin(&meter.feedback);
        let generation = meter.generation.load(Relaxed);
        let requested = buf.len().div_ceil(channels) as u32;
        if requested > meter.period.load(Relaxed) {
            meter.period.store(requested, Relaxed);
        }
        // Consume a whole contiguous span at a time. No locks, heap allocation,
        // file access or waiting on the device callback, including underflow.
        let mut remaining = buf;
        while !remaining.is_empty() {
            while current
                .as_ref()
                .is_none_or(|b| b.generation != generation || index == BLOCK)
            {
                current = rx.pop().ok();
                index = 0;
                let Some(b) = &current else {
                    if playing == Some(generation) {
                        #[cfg(test)]
                        meter
                            .first_gap
                            .fetch_min(meter.played_frames.load(Relaxed), Relaxed);
                        meter
                            .missing
                            .fetch_add(remaining.len().div_ceil(channels) as u32, Relaxed);
                    }
                    clicks.silence(remaining, channels);
                    return;
                };
                if b.generation == generation && b.epoch == meter.epoch.load(Relaxed) {
                    meter.beat.store(b.beat.to_bits(), Relaxed);
                    meter.peak.store(b.peak.to_bits(), Relaxed);
                    for (n, l) in meter.levels.iter().zip(b.levels) {
                        n.store(l.to_bits(), Relaxed)
                    }
                }
            }
            let Some(b) = &mut current else { return };
            // Prime before the first audible frame. A 96-frame device can
            // exhaust a single 256-frame block on its third callback, even
            // though the first callback easily fits. A short final block never
            // waits for data that won't be produced.
            if playing != Some(generation) {
                let queued = rx.slots();
                let period = remaining.len().div_ceil(channels);
                let needed = period
                    .div_ceil(BLOCK)
                    .max(2)
                    .min(rx.buffer().capacity() + 1);
                if !b.finished && queued + 1 < needed {
                    // Peeking does not advance the ring. A short song can
                    // end in a later block before we reach a full period.
                    let has_end = queued > 0
                        && rx.read_chunk(queued).is_ok_and(|chunk| {
                            let (a, b) = chunk.as_slices();
                            a.iter()
                                .chain(b)
                                .any(|block| block.generation == generation && block.finished)
                        });
                    if !has_end {
                        clicks.silence(remaining, channels);
                        return;
                    }
                }
                // Publish exactly once per start, after the priming checks pass.
                let latency = info
                    .map(cpal::OutputCallbackInfo::timestamp)
                    .and_then(|t| t.playback.duration_since(&t.callback))
                    .unwrap_or_default();
                let start = meter.clock.elapsed() + latency.min(Duration::from_secs(1));
                meter.started_ns.store(start.as_nanos() as u64, Relaxed);
                meter.started_generation.store(generation, Release);
                playing = Some(generation);
            }
            let count = (BLOCK - index).min(remaining.len().div_ceil(channels));
            let (out, tail) = remaining.split_at_mut((count * channels).min(remaining.len()));
            let frames = &mut b.frames[index..index + count];
            clicks.mix(frames);
            for (frame, pair) in out.chunks_mut(channels).zip(frames) {
                if channels == 2 && frame.len() == 2 {
                    frame[0] = T::from_sample(pair[0]);
                    frame[1] = T::from_sample(pair[1]);
                } else {
                    for (i, s) in frame.iter_mut().enumerate() {
                        *s = T::from_sample(if channels == 1 {
                            (pair[0] + pair[1]) * 0.5
                        } else {
                            pair.get(i).copied().unwrap_or(0.)
                        });
                    }
                }
            }
            index += count;
            #[cfg(test)]
            meter.played_frames.fetch_add(count as u32, Relaxed);
            if index == BLOCK && b.finished && meter.generation.load(Relaxed) == generation {
                playing = None;
                meter.ended.store(b.epoch, Relaxed);
            }
            remaining = tail;
        }
    }
}

#[test]
fn callback_handles_mismatched_device_buffers_underflow_and_seek() {
    let meter = Arc::new(Meter {
        generation: 1.into(),
        ..Default::default()
    });
    let (mut tx, rx) = rtrb::RingBuffer::new(4);
    let mut write = device_writer(2, rx, meter.clone());
    let onset = PlaybackStart {
        meter: meter.clone(),
        generation: 1,
    };
    let block = |generation, value, finished| Block {
        frames: [[value, -value]; BLOCK],
        beat: 1.,
        generation,
        epoch: 0,
        peak: value,
        levels: [value; MAX_TRACKS],
        finished,
    };
    let mut buf = [1_f32; 96 * 2];
    write(&mut buf);
    assert!(buf.iter().all(|s| *s == 0.));
    assert!(tx.push(block(1, 0.25, false)).is_ok());
    for _ in 0..3 {
        write(&mut buf);
        assert!(buf.iter().all(|&v| v == 0.));
    }
    assert_eq!(meter.missing.load(Relaxed), 0);
    assert!(onset.time().is_none());
    assert!(tx.push(block(1, 0.25, false)).is_ok());
    write(&mut buf);
    assert!(onset.time().is_some());
    assert!(
        buf.as_chunks::<2>()
            .0
            .iter()
            .all(|pair| *pair == [0.25, -0.25])
    );
    meter.generation.store(2, Relaxed);
    assert!(tx.push(block(1, 0.375, false)).is_ok());
    assert!(tx.push(block(2, 0.5, false)).is_ok());
    assert!(tx.push(block(2, 0.75, true)).is_ok());
    let mut large = [0.; 480 * 2];
    write(&mut large);
    assert!(
        large[..512]
            .as_chunks::<2>()
            .0
            .iter()
            .all(|pair| *pair == [0.5, -0.5])
    );
    assert!(
        large[512..]
            .as_chunks::<2>()
            .0
            .iter()
            .all(|pair| *pair == [0.75, -0.75])
    );
    assert_ne!(meter.ended.load(Relaxed), 0);
    write(&mut buf);
    assert!(
        buf[..64]
            .as_chunks::<2>()
            .0
            .iter()
            .all(|pair| *pair == [0.75, -0.75])
    );
    assert!(buf[64..].iter().all(|s| *s == 0.));
    assert_eq!(meter.ended.load(Relaxed), 0);
    assert_eq!(meter.missing.load(Relaxed), 0);
    meter.generation.store(3, Relaxed);
    assert!(tx.push(block(3, 0.3, false)).is_ok());
    write(&mut large);
    assert_eq!(
        meter.missing.load(Relaxed),
        0,
        "startup priming is not a dropout"
    );
    assert!(large.iter().all(|&sample| sample == 0.));
    assert!(tx.push(block(3, 0.4, false)).is_ok());
    write(&mut large);
    assert_eq!(large[0], 0.3);
    write(&mut buf);
    assert_eq!(
        meter.missing.load(Relaxed),
        64,
        "the last 64 stereo frames were missing"
    );
}
