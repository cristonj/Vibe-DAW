//! Mix project tracks for live playback, previews, and offline exports.

use crate::{
    files::{self, Sample},
    model::*,
};
use anyhow::{Context, Result, bail, ensure};
use cpal::{
    FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, StreamTrait},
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
mod channel;
mod click;
#[cfg(test)]
mod continuity_tests;
mod delivery;
pub mod devices;
mod drafts;
mod ears;
#[cfg(test)]
mod engine_tests;
mod feedback;
mod hands;
#[cfg(target_os = "linux")]
mod linux_timing;
mod live;
#[cfg(target_os = "macos")]
mod mac_timing;
mod offline;
pub use click::CountIn;
pub(crate) use delivery::{Format, Mix as MixOptions, ffmpeg};
mod performance;
mod rack;
mod recording;
mod renderer;
mod scope;
mod strip;
mod timbre;
#[cfg(target_os = "macos")]
use mac_timing::wait as audio_wait;
#[allow(unused_imports)]
#[cfg(test)]
pub use offline::export;
#[cfg(test)]
use offline::wav;
pub use offline::{EXPORT_RATE, Stems, preview, preview_seconds, render_range, render_track};
#[cfg(not(target_os = "macos"))]
use std::thread::sleep as audio_wait;
#[cfg(test)]
mod stress;
pub use ears::Ears;
pub use feedback::Feedback;
pub use hands::{Hands, Touch, instrument, voice};
use live::{Control, Mix};
pub use scope::Listener;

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
#[derive(Clone, PartialEq)]
pub struct Recording {
    // Drafts pack just the requested windows into sample.frames.
    windows: Option<Arc<drafts::Windows>>,
    sample: Arc<Sample>,
    rate: f64,
    offset: f64,
    gain: f32,
    fade_in: f32,
    fade_out: f32,
    reverse: bool,
    repeat: bool,
    looped: Option<(f64, f64, f64)>,
    equal: bool,
    raw: bool,
    /// Reads between samples at the rate this plays at.
    kernel: Arc<crate::dsp::sinc::Kernel>,
    /// Source samples per output sample.
    ratio: f64,
}
struct Event {
    performance: Option<Box<performance::Performance>>,
    midi: Option<rack::Signal>,
    /// How the pitch and color of a plug-in's note move while it sounds.
    touch: Option<Box<rack::Touch>>,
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
    strip: Option<Box<strip::Strip>>,
    bpm: f32,
    pre_fader: bool,
    frozen: bool,
    events: Vec<Event>,
    cursor: usize,
    active: Vec<Voice>,
    next_frame: u64,
    next_source: u64,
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
fn audibility(p: &Project) -> [bool; MAX_TRACKS] {
    let solo = p.tracks.iter().any(|t| t.solo && !t.disabled);
    let mut active = [false; MAX_TRACKS];
    if !solo {
        for (i, t) in p.tracks.iter().enumerate() {
            active[i] = !t.disabled && !t.mute;
        }
        return active;
    }
    for i in p.order().unwrap_or_default().into_iter().rev() {
        let t = &p.tracks[i];
        let r = t.routing;
        active[i] = !t.disabled
            && !t.mute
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
        active[i] |= t.bus && !t.disabled && !t.mute;
    }
    active
}
fn graph(p: &Project, sr: u32) -> Vec<(usize, Routing, f32)> {
    p.order()
        .unwrap_or_default()
        .into_iter()
        .filter(|&i| !p.tracks[i].disabled)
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
fn direct_mix(graph: &[(usize, Routing, f32)]) -> bool {
    graph.iter().all(|(_, r, _)| {
        r.output.is_none() && r.duck.is_none() && r.sends.iter().all(|(to, _)| to.is_none())
    })
}
pub struct Renderer {
    direct: bool,
    strip: Option<Box<strip::Strip>>,
    graph: Vec<(usize, Routing, f32)>,
    env: [f32; MAX_TRACKS],
    dry: bool,
    tracks: Vec<(usize, Channel)>,
    peaks: [Frame; MAX_TRACKS],
    /// The loudest the mix has been before its soft limit.
    over: f32,
    /// Pre-allocated routed scratch buffers (cleared only for active graph nodes).
    inputs: Box<[[f32; 2]; MAX_TRACKS]>,
    levels: Box<[f32; MAX_TRACKS]>,
    /// The channel a display follows and its latest frame.
    tap: usize,
    tapped: Frame,
    rate: f64,
    clock: Clock,
    position: u64,
    end: u64,
    cycle: Option<(u64, u64)>,
    master: Gain<1>,
    /// Moves `master` along the master's volume lane.
    fade: Option<Box<automation::Motion>>,
    /// Frames each track already rendered, and the positions they cover.
    ahead: Vec<Vec<Frame>>,
    ahead_from: u64,
    ahead_to: u64,
}
const BLOCK: usize = 256;
fn queue_capacity(rate: u32) -> usize {
    // A delayed device can return several periods at once. Storage for that
    // backlog is separate from the lead used to budget live edit latency.
    (rate as usize).div_ceil(2 * BLOCK).max(8)
}
fn max_render_lead(rate: u32) -> usize {
    (rate as usize).div_ceil(5 * BLOCK).max(8)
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
    levels: Levels,
    finished: bool,
}
/// How loud each track and the mix are, left and right.
#[derive(Clone, Copy)]
pub struct Levels {
    pub tracks: [Frame; MAX_TRACKS],
    pub mix: Frame,
    /// The mix before the soft limit that keeps it under 0 dB. A limiter the
    /// person added counts as part of the mix.
    pub over: f32,
    /// Decibels the gate, compressor and limiter take off, on the followed
    /// track and on the mix.
    pub cut: [[f32; 3]; 2],
}
impl Default for Levels {
    fn default() -> Self {
        Self {
            tracks: [[0.; 2]; MAX_TRACKS],
            mix: [0.; 2],
            over: 0.,
            cut: [[0.; 3]; 2],
        }
    }
}
/// The highest levels heard since the interface last looked.
struct Peaks {
    tracks: [[AtomicU32; 2]; MAX_TRACKS],
    mix: [AtomicU32; 2],
    over: AtomicU32,
    cut: [[AtomicU32; 3]; 2],
}
impl Default for Peaks {
    fn default() -> Self {
        Self {
            tracks: std::array::from_fn(|_| Default::default()),
            mix: Default::default(),
            over: 0.into(),
            cut: Default::default(),
        }
    }
}
impl Peaks {
    fn raise(&self, l: &Levels) {
        // Levels are never negative, so their bits sort like the numbers do.
        let hold = |a: &AtomicU32, v: f32| {
            a.fetch_max(v.max(0.).to_bits(), Relaxed);
        };
        for (a, v) in self.tracks.iter().zip(&l.tracks) {
            // Most tracks are silent or absent. Skip their atomics.
            if *v != [0.; 2] {
                hold(&a[0], v[0]);
                hold(&a[1], v[1]);
            }
        }
        for (a, v) in self.mix.iter().zip(l.mix) {
            hold(a, v);
        }
        hold(&self.over, l.over);
        for (a, v) in self.cut.iter().flatten().zip(l.cut.iter().flatten()) {
            hold(a, *v);
        }
    }
    fn take(&self) -> Levels {
        let get = |a: &AtomicU32| f32::from_bits(a.swap(0, Relaxed));
        Levels {
            tracks: std::array::from_fn(|i| [0, 1].map(|k| get(&self.tracks[i][k]))),
            mix: [0, 1].map(|k| get(&self.mix[k])),
            over: get(&self.over),
            cut: [0, 1].map(|i| [0, 1, 2].map(|k| get(&self.cut[i][k]))),
        }
    }
}
// Pair each rendered block's start beat with its predicted device presentation
// time. The UI reads the last audible block, even across a queued loop boundary.
#[derive(Default)]
struct Presentation {
    slots: [AtomicU64; 32],
    head: AtomicU32,
}
impl Presentation {
    fn publish(&self, beat: f32, time: Duration) {
        let n = self.head.load(Relaxed);
        let stamp = ((beat.to_bits() as u64) << 32) | time.as_micros() as u32 as u64;
        self.slots[n as usize % self.slots.len()].store(stamp, Release);
        self.head.store(n.wrapping_add(1), Release);
    }
    fn audible(&self, now: Duration) -> Option<(f32, f64)> {
        let head = self.head.load(Acquire);
        for i in 1..=head.min(self.slots.len() as u32) {
            let pair = self.slots[(head - i) as usize % self.slots.len()].load(Acquire);
            let us = (now.as_micros() as u32).wrapping_sub(pair as u32) as i32;
            if us >= 0 {
                return Some((
                    f32::from_bits((pair >> 32) as u32),
                    f64::from(us.min(40000)) / 1e6,
                ));
            }
        }
        None
    }
}
#[test]
fn presentation_follows_audible_block_across_loop_and_timer_wrap() {
    let timeline = Presentation::default();
    let first = Duration::from_micros(u32::MAX as u64 - 500);
    timeline.publish(15.99, first);
    timeline.publish(0., first + Duration::from_micros(5333));
    assert_eq!(timeline.audible(first - Duration::from_micros(1)), None);
    assert_eq!(
        timeline.audible(first + Duration::from_micros(5332)),
        Some((15.99, 0.005332))
    );
    assert_eq!(
        timeline.audible(first + Duration::from_micros(5334)),
        Some((0., 0.000001))
    );
}
struct Meter {
    presentation: Presentation,
    feedback: feedback::Trigger,
    scope: scope::Scope,
    clock: Instant,
    started_ns: AtomicU64,
    started_generation: AtomicU32,
    levels: Peaks,
    /// How loud the metronome and the count-in are. Zero is off.
    click: [AtomicU32; 2],
    generation: AtomicU32,
    beat: AtomicU32,
    epoch: AtomicU32,
    ended: AtomicU32,
    failed: AtomicBool,
    missing: AtomicU32,
    #[cfg(test)]
    applied: AtomicU32,
    #[cfg(test)]
    lowest: AtomicU32,
    #[cfg(test)]
    dry: AtomicU32,
    #[cfg(test)]
    first_gap: AtomicU32,
    #[cfg(test)]
    played_frames: AtomicU32,
    period: AtomicU32,
    /// Microseconds between a callback and its sound.
    lag: AtomicU32,
}
impl Default for Meter {
    fn default() -> Self {
        Self {
            presentation: Default::default(),
            feedback: feedback::Trigger::new(48_000),
            scope: scope::Scope::new(48_000),
            clock: Instant::now(),
            started_ns: 0.into(),
            started_generation: u32::MAX.into(),
            levels: Default::default(),
            click: [0.into(), 0.into()],
            generation: 0.into(),
            beat: 0.into(),
            epoch: 0.into(),
            ended: u32::MAX.into(),
            failed: false.into(),
            missing: 0.into(),
            #[cfg(test)]
            applied: 0.into(),
            #[cfg(test)]
            lowest: u32::MAX.into(),
            #[cfg(test)]
            dry: 0.into(),
            #[cfg(test)]
            first_gap: u32::MAX.into(),
            #[cfg(test)]
            played_frames: 0.into(),
            period: 0.into(),
            lag: 0.into(),
        }
    }
}
struct Command {
    exact_end: Option<f32>,
    project: Project,
    beat: f32,
    count: Option<CountIn>,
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
        let mut out = devices::output()?;
        steady(&mut out.config);
        Self::on(&out).or_else(|e| {
            // Not every device takes every buffer size.
            let usual = cpal::BufferSize::Default;
            if out.config.buffer_size == usual {
                return Err(e);
            }
            out.config.buffer_size = usual;
            Self::on(&out)
        })
    }
    fn on(out: &devices::Opened) -> Result<Self> {
        let rate = out.config.sample_rate.0;
        let meter = Arc::new(Meter {
            feedback: feedback::Trigger::new(rate),
            scope: scope::Scope::new(rate),
            ..Default::default()
        });
        let capacity = queue_capacity(rate);
        let (send, recv) = rtrb::RingBuffer::new(capacity);
        let stream = match out.format {
            SampleFormat::F32 => stream::<f32>(out, recv, meter.clone()),
            SampleFormat::I16 => stream::<i16>(out, recv, meter.clone()),
            SampleFormat::U16 => stream::<u16>(out, recv, meter.clone()),
            SampleFormat::I32 => stream::<i32>(out, recv, meter.clone()),
            SampleFormat::I24 => stream::<cpal::I24>(out, recv, meter.clone()),
            SampleFormat::U32 => stream::<u32>(out, recv, meter.clone()),
            SampleFormat::F64 => stream::<f64>(out, recv, meter.clone()),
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
        self.start_song(
            if playing {
                p.clone()
            } else {
                Project::default()
            },
            beat,
            playing,
            None,
        )
    }
    /// Sets how loud the metronome and the count-in are, from 0 to 1.
    pub fn click(&self, song: f32, count: f32) {
        for (to, level) in self.meter.click.iter().zip([song, count]) {
            to.store(level.to_bits(), Relaxed);
        }
    }
    /// Play from before `count.start`, counting up to it, and keep going past
    /// the end of the song. A loop still repeats.
    pub(crate) fn record_along(&self, project: Project, count: CountIn) {
        let (beat, _) = count.lead(&project);
        self.start(project, beat, true, Some(MAX_BEATS), Some(count));
    }
    pub(crate) fn start_song(
        &self,
        project: Project,
        beat: f32,
        playing: bool,
        exact_end: Option<f32>,
    ) {
        self.start(project, beat, playing, exact_end, None);
    }
    fn start(
        &self,
        project: Project,
        beat: f32,
        playing: bool,
        exact_end: Option<f32>,
        count: Option<CountIn>,
    ) {
        let m = &self.meter;
        let generation = m.generation.fetch_add(1, Relaxed) + 1;
        let epoch = m.epoch.fetch_add(1, Relaxed).wrapping_add(1);
        m.presentation.head.store(0, Release);
        m.missing.store(0, Relaxed);
        m.beat.store(beat.to_bits(), Relaxed);
        m.levels.take();
        let _ = self.tx.send(Command {
            project,
            exact_end,
            count,
            jump: true,
            epoch,
            beat,
            playing,
            generation,
        });
    }
    pub fn refresh(&self, project: &Project, beat: f32, jump: bool) {
        self.refresh_song(project.clone(), beat, jump, None)
    }
    pub(crate) fn refresh_song(
        &self,
        project: Project,
        beat: f32,
        jump: bool,
        exact_end: Option<f32>,
    ) {
        let epoch = if jump {
            let epoch = self.meter.epoch.fetch_add(1, Relaxed).wrapping_add(1);
            self.meter.presentation.head.store(0, Release);
            self.meter.beat.store(beat.to_bits(), Relaxed);
            epoch
        } else {
            self.meter.epoch.load(Relaxed)
        };
        let _ = self.tx.send(Command {
            epoch,
            project,
            exact_end,
            count: None,
            jump,
            beat,
            generation: self.meter.generation.load(Relaxed),
            playing: true,
        });
    }
    pub(crate) fn audible_position(&self) -> Option<(f32, f64)> {
        let m = &self.meter;
        let now = m.clock.elapsed();
        m.presentation.audible(now).or_else(|| {
            // While the device primes, hold the first beat rather than showing
            // the newest block already queued for a future presentation time.
            let head = m.presentation.head.load(Acquire);
            (head > 0).then(|| {
                let oldest = head.saturating_sub(m.presentation.slots.len() as u32);
                let pair = m.presentation.slots[oldest as usize % m.presentation.slots.len()]
                    .load(Acquire);
                (f32::from_bits((pair >> 32) as u32), 0.)
            })
        })
    }
    /// Seconds between handing sound to the device and hearing it, by its own count.
    pub fn lag(&self) -> f64 {
        f64::from(self.meter.lag.load(Relaxed)) / 1e6
    }
    pub fn missed_frames(&self) -> u32 {
        self.meter.missing.load(Relaxed)
    }
    /// The highest levels since the last call, so a short peak is never missed.
    pub fn take_levels(&self) -> Levels {
        self.meter.levels.take()
    }
    /// The beat, whether the song ended and whether the device failed.
    pub fn status(&self) -> (f32, bool, bool) {
        let m = &self.meter;
        (
            f32::from_bits(m.beat.load(Relaxed)),
            m.ended.load(Relaxed) == m.epoch.load(Relaxed),
            m.failed.load(Relaxed),
        )
    }
}
/// Windows wakes the device thread when the system is busy up to 50 ms late,
/// and its own buffer holds 22 ms. Ask for one that outlasts the delay. Other
/// systems run the callback with a real-time guarantee.
fn steady(config: &mut cpal::StreamConfig) {
    // A size the musician chose stays.
    if cfg!(windows) && config.buffer_size == cpal::BufferSize::Default {
        config.buffer_size = cpal::BufferSize::Fixed(config.sample_rate.0 / 20);
    }
}
fn stream<T: SizedSample + FromSample<f32> + 'static>(
    out: &devices::Opened,
    rx: rtrb::Consumer<Block>,
    meter: Arc<Meter>,
) -> Result<cpal::Stream> {
    let (cfg, first) = (&out.config, out.pair);
    let channels = cfg.channels as usize;
    let fail = meter.clone();
    let rate = cfg.sample_rate.0;
    let mut mute = Mute::new(rate);
    let mut fill = timed_device_writer(channels, rate, rx, meter);
    Ok(out.device.build_output_stream(
        cfg,
        move |buf: &mut [T], info| {
            fill(buf, Some(info));
            // The mix is written to the first pair. The others are silent.
            if first > 0 {
                for frame in buf.chunks_exact_mut(channels) {
                    frame.swap(0, first);
                    frame.swap(1, first + 1);
                }
            }
            mute.apply(buf, channels, muted());
        },
        move |_| fail.failed.store(true, Relaxed),
        None,
    )?)
}
static MUTED: AtomicBool = AtomicBool::new(false);
/// Silences the speakers and nothing else. The song still plays, its meters
/// move, and keys and pads that sound on their own are silent too.
pub fn mute(on: bool) {
    // Tests share one process, and none of them has speakers.
    MUTED.store(on && !cfg!(test), Relaxed);
}
pub fn muted() -> bool {
    MUTED.load(Relaxed)
}
/// The speaker switch, last before the device. It fades over 5 ms, so it never
/// clicks, and leaves every sample alone while the sound is on.
struct Mute {
    open: f32,
    step: f32,
}
impl Mute {
    fn new(rate: u32) -> Self {
        Self {
            open: if muted() { 0. } else { 1. },
            step: 1. / (rate as f32 * 0.005),
        }
    }
    fn apply<T: SizedSample + FromSample<f32>>(
        &mut self,
        buf: &mut [T],
        channels: usize,
        muted: bool,
    ) {
        let step = if muted { -self.step } else { self.step };
        for frame in buf.chunks_mut(channels) {
            if self.open == 1. && !muted {
                return;
            }
            self.open = (self.open + step).clamp(0., 1.);
            for s in frame {
                *s = if self.open == 0. {
                    T::EQUILIBRIUM
                } else {
                    s.mul_amp(cpal::Sample::to_sample(self.open))
                };
            }
        }
    }
}
#[test]
fn the_speaker_switch_fades_and_never_touches_a_sample_while_on() {
    let song: Vec<i16> = (0..2000).map(|i| 9000 + i).collect();
    let mut mute = Mute {
        open: 1.,
        step: 1. / 240.,
    };
    let mut heard = song.clone();
    mute.apply(&mut heard, 2, false);
    assert_eq!(heard, song);
    mute.apply(&mut heard, 2, true);
    assert!(heard[0] > 8900 && heard[480..].iter().all(|&s| s == 0));
    assert!(heard.windows(3).all(|w| (w[0] - w[2]).abs() < 60));
    let mut back = song.clone();
    mute.apply(&mut back, 2, false);
    assert!(back[0] < 100 && back[482..] == song[482..]);
}
#[cfg(test)]
fn device_writer<T: SizedSample + FromSample<f32>>(
    channels: usize,
    rx: rtrb::Consumer<Block>,
    meter: Arc<Meter>,
) -> impl FnMut(&mut [T]) {
    let mut fill = timed_device_writer(channels, 48000, rx, meter);
    move |buf| fill(buf, None)
}
fn timed_device_writer<T: SizedSample + FromSample<f32>>(
    channels: usize,
    rate: u32,
    mut rx: rtrb::Consumer<Block>,
    meter: Arc<Meter>,
) -> impl FnMut(&mut [T], Option<&cpal::OutputCallbackInfo>) {
    let mut playing = None;
    let mut current = None::<Block>;
    let mut index = 0;
    let mut clicks = feedback::Monitor::new(&meter.feedback);
    #[cfg(target_os = "linux")]
    let mut urgent = linux_timing::Request::new();
    #[cfg(windows)]
    let mut pinned = false;
    // The last frame heard and how far back in the music is after a gap.
    let mut last = [0f32; 2];
    let mut entry = 1f32;
    let glide = 1. / (rate as f32 * 0.003);
    move |buf: &mut [T], info| {
        #[cfg(windows)]
        if !std::mem::replace(&mut pinned, true) {
            live::AudioTask::pin();
        }
        #[cfg(target_os = "linux")]
        urgent.send();
        clicks.begin(&meter.feedback);
        let generation = meter.generation.load(Relaxed);
        let requested = buf.len().div_ceil(channels) as u32;
        if requested > meter.period.load(Relaxed) {
            meter.period.store(requested, Relaxed);
        }
        // Consume a whole contiguous span at a time. No locks, heap allocation,
        // file access or waiting on the device callback, including underflow.
        let latency = info
            .map(cpal::OutputCallbackInfo::timestamp)
            .and_then(|t| t.playback.duration_since(&t.callback))
            .unwrap_or_default();
        // CPAL reports the free space on Windows. What is still to be heard
        // before this callback's sound is the rest of the buffer.
        let latency = if cfg!(windows) && info.is_some() {
            let whole = meter.period.load(Relaxed).max(requested);
            Duration::from_secs_f64((whole - requested) as f64 / rate as f64)
        } else {
            latency
        };
        meter.lag.store(latency.as_micros() as u32, Relaxed);
        let start = meter.clock.elapsed() + latency.min(Duration::from_secs(1));
        #[cfg(test)]
        if playing == Some(generation) {
            meter.lowest.fetch_min(rx.slots() as u32, Relaxed);
            // Everything was free, so the device had already run out.
            if info.is_some() && requested >= meter.period.load(Relaxed) {
                meter.dry.fetch_add(1, Relaxed);
            }
        }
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
                    // Fade out of a gap and back in, so it never clicks.
                    if last != [0.; 2] {
                        for out in remaining.chunks_mut(channels) {
                            for (i, s) in out.iter_mut().enumerate().take(2) {
                                last[i] *= 1. - 4. * glide;
                                if last[i].abs() < 1e-4 {
                                    last[i] = 0.;
                                }
                                *s = T::from_sample(last[i]);
                            }
                        }
                        last = [0.; 2];
                        entry = 0.;
                    }
                    return;
                };
                if b.generation == generation && b.epoch == meter.epoch.load(Relaxed) {
                    meter.beat.store(b.beat.to_bits(), Relaxed);
                    meter.levels.raise(&b.levels);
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
                meter.started_ns.store(start.as_nanos() as u64, Relaxed);
                meter.started_generation.store(generation, Release);
                playing = Some(generation);
            }
            if index == 0 && b.epoch == meter.epoch.load(Relaxed) {
                let offset = requested as usize - remaining.len().div_ceil(channels);
                meter.presentation.publish(
                    b.beat,
                    start + Duration::from_secs_f64(offset as f64 / rate as f64),
                );
            }
            let count = (BLOCK - index).min(remaining.len().div_ceil(channels));
            let (out, tail) = remaining.split_at_mut((count * channels).min(remaining.len()));
            let frames = &mut b.frames[index..index + count];
            if entry < 1. {
                for f in frames.iter_mut() {
                    *f = f.map(|v| v * entry);
                    entry = (entry + glide).min(1.);
                }
            }
            last = if playing == Some(generation) && !(b.finished && index + count == BLOCK) {
                frames[count - 1]
            } else {
                [0.; 2]
            };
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
        levels: Levels {
            mix: [value; 2],
            ..Default::default()
        },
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

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
#[test]
fn demo_hash() {
    let mut r = Renderer::new(&Project::demo(), 48000, false);
    let mut h = 0u64;
    while let Some(pair) = r.next() {
        for x in pair {
            h = h.wrapping_mul(16777619) ^ x.to_bits() as u64;
        }
    }
    assert_eq!(h, 9029359440995710060);
}
