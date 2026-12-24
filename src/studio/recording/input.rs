//! Device discovery and capture live off the UI thread. The input callback
//! routes channels, meters, and publishes bounded chunks to a single consumer.
//! It never allocates or writes files. Hearing the input is up to the musician.
use crate::{audio, files, model::*};
use anyhow::{Context, Result, bail, ensure};
use cpal::{
    FromSample, SampleFormat, SizedSample, SupportedStreamConfig,
    traits::{DeviceTrait, StreamTrait},
};
use std::{
    io::{Cursor, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) struct Input {
    pub name: String,
    pub config: SupportedStreamConfig,
    pub device: Option<cpal::Device>,
}

pub(super) fn inputs() -> Result<Vec<Input>> {
    let mut list = Vec::new();
    for (name, device) in audio::devices::inputs() {
        let Ok(config) = device.default_input_config() else {
            continue;
        };
        if !(8_000..=192_000).contains(&config.sample_rate().0) || config.channels() == 0 {
            continue;
        }
        list.push(Input {
            name,
            config,
            device: Some(device),
        });
    }
    ensure!(
        !list.is_empty(),
        "No input found. Connect a microphone or audio interface and check microphone access in system settings."
    );
    Ok(list)
}

/// Include the embedded WAV's base64 overhead and leave space for the new
/// track, clip, and document wrapper. The frame budget is shared with imports.
#[derive(Clone, Copy, Default)]
pub(super) struct Room {
    used_frames: usize,
    frames: usize,
    bytes: usize,
    seconds: f64,
}
impl Room {
    pub fn available(p: &Project, start: f32) -> Result<Self> {
        p.validate()?;
        Self::holds(p, 1)?;
        ensure!(
            start >= 0. && MAX_BEATS - start >= 0.01,
            "Move the playhead earlier in the song to record."
        );
        let (used_frames, _) = files::used_audio(p);
        let frames = files::MAX_FRAMES.saturating_sub(used_frames);
        let encoded: usize = p
            .used_sample_indices()
            .into_iter()
            .filter_map(|i| p.samples.get(i))
            .map(|s| s.encoded_len().div_ceil(3) * 4 + 3)
            .sum();
        let left = (files::MAX_FILE as usize)
            .saturating_sub(serde_json::to_vec(p)?.len() + encoded + 4096);
        let bytes = (left / 4 * 3)
            .min(files::MAX_FILE as usize / 2)
            .saturating_sub(68);
        let seconds = p.clock().span(start as f64, MAX_BEATS as f64);
        ensure!(frames > 0, "{}", files::audio_limit_message(used_frames));
        ensure!(bytes >= 3, "{}", files::file_limit_message(encoded * 3 / 4));
        Ok(Self {
            used_frames,
            frames,
            bytes,
            seconds,
        })
    }

    /// Whether every one of `inputs` can get a track and a clip of its own. The
    /// first needs a new track too when its clip does not fit on the chosen one.
    pub fn holds(p: &Project, inputs: usize) -> Result<()> {
        let clips: usize = p.tracks.iter().map(|t| t.clips.len()).sum();
        let all = if inputs > 1 { " for every input" } else { "" };
        ensure!(
            p.tracks.len() + inputs <= MAX_TRACKS,
            "Remove a track to make room{all} before recording."
        );
        ensure!(
            clips + inputs <= 4096,
            "Remove a clip to make room{all} before recording."
        );
        Ok(())
    }

    pub fn used_minutes(self) -> f64 {
        files::audio_minutes(self.used_frames)
    }

    /// How many frames each of `routes` can record at the same time.
    pub fn limit(self, rate: u32, routes: &[Route]) -> usize {
        let channels: usize = routes.iter().map(|r| r.channels()).sum();
        (self.frames / routes.len().max(1))
            .min(self.bytes / (3 * channels.max(1)))
            .min((self.seconds * rate as f64) as usize)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Route {
    pub first: usize,
    pub stereo: bool,
}
impl Route {
    pub fn channels(self) -> usize {
        if self.stereo { 2 } else { 1 }
    }
    pub fn label(self) -> String {
        if self.stereo {
            format!("Inputs {} + {} (stereo)", self.first + 1, self.first + 2)
        } else {
            format!("Input {} (mono)", self.first + 1)
        }
    }
}

const CHECK: u8 = 0;
const RECORD: u8 = 1;
const STOP: u8 = 2;
const DISCARD: u8 = 3;

struct State {
    clock: Instant,
    /// When the first recorded frame was heard, in nanoseconds after `clock`.
    began: AtomicU64,
    delay: AtomicUsize,
    /// Microseconds between a sound and its callback, by the device's count.
    lag: AtomicU32,
    mode: AtomicU8,
    peak: AtomicU32,
    frames: AtomicUsize,
    callbacks: AtomicUsize,
    overflow: AtomicBool,
    disconnected: AtomicBool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            clock: Instant::now(),
            began: Default::default(),
            delay: Default::default(),
            lag: Default::default(),
            mode: Default::default(),
            peak: Default::default(),
            frames: Default::default(),
            callbacks: Default::default(),
            overflow: Default::default(),
            disconnected: Default::default(),
        }
    }
}
pub(super) struct Take {
    /// One for each input, all starting at the same moment.
    pub samples: Vec<Arc<files::Sample>>,
    pub notice: Option<&'static str>,
}

pub(super) struct Capture {
    state: Arc<State>,
    pub result: Receiver<Result<Option<Take>>>,
    pub rate: u32,
    pub limit: usize,
    pub needs_playback: bool,
    pub playing: bool,
}

impl Capture {
    pub fn start(
        input: Input,
        routes: Vec<Route>,
        limit: usize,
        check: bool,
        playback: Option<audio::PlaybackStart>,
        hidden: f64,
        heard: Option<rtrb::Producer<Frame>>,
    ) -> Result<Self> {
        let rate = input.config.sample_rate().0;
        ensure!(
            !routes.is_empty()
                && routes
                    .iter()
                    .all(|r| r.first + r.channels() <= input.config.channels() as usize),
            "Select available input channels."
        );
        ensure!(limit > 0, "No room left for this recording.");
        let state = Arc::new(State::default());
        if !check {
            state.mode.store(RECORD, Relaxed);
        }
        let status = state.clone();
        let needs_playback = playback.is_some();
        let (tx, result) = mpsc::channel();
        thread::Builder::new()
            .name("Vibe input".into())
            .spawn(move || {
                let result = run(input, routes, limit, playback, hidden, heard, status);
                let _ = tx.send(result);
            })?;
        Ok(Self {
            state,
            result,
            rate,
            limit,
            needs_playback,
            playing: false,
        })
    }
    /// Seconds between a sound and its callback, by the device's own count.
    pub fn lag(&self) -> f64 {
        f64::from(self.state.lag.load(Relaxed)) / 1e6
    }
    /// When the first recorded frame was heard.
    pub fn began(&self) -> Option<Instant> {
        match self.state.began.load(Relaxed) {
            0 => None,
            ns => Some(self.state.clock + Duration::from_nanos(ns)),
        }
    }
    pub fn delay(&self, seconds: f64) {
        self.state
            .delay
            .store((seconds * self.rate as f64).round() as usize, Relaxed);
    }
    pub fn ready(&self) -> bool {
        self.state.callbacks.load(Relaxed) > 0
    }
    pub fn checking(&self) -> bool {
        self.state.mode.load(Relaxed) == CHECK
    }
    pub fn finishing(&self) -> bool {
        self.state.mode.load(Relaxed) >= STOP
    }
    pub fn discarded(&self) -> bool {
        self.state.mode.load(Relaxed) == DISCARD
    }
    pub fn record(&self) {
        self.state.mode.store(RECORD, Relaxed);
    }
    pub fn finish(&self, keep: bool) {
        self.state
            .mode
            .store(if keep { STOP } else { DISCARD }, Relaxed);
    }
    pub fn level(&self) -> f32 {
        f32::from_bits(self.state.peak.swap(0, Relaxed))
    }
    pub fn frames(&self) -> usize {
        self.state.frames.load(Relaxed)
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.finish(false);
    }
}

// Both clocks are relative to Instant on this machine. CPAL stream clocks
// can have unrelated origins, so only use their local callback deltas.
fn alignment(first: Instant, playback: Instant, rate: u32) -> (usize, usize) {
    let frames = |dt: Duration| (dt.as_secs_f64() * rate as f64).round() as usize;
    if playback > first {
        (frames(playback - first), 0)
    } else {
        (0, frames(first - playback))
    }
}

pub(super) type Frame = [f32; 2];
struct Sink {
    state: Arc<State>,
    /// A frame of every input in turn.
    tx: rtrb::Producer<Frame>,
    routes: Vec<Route>,
    /// What the musician hears of it.
    heard: Option<rtrb::Producer<Frame>>,
    width: usize,
    rate: u32,
    limit: usize,
    playback: Option<audio::PlaybackStart>,
    /// Joins a song that already plays, so the first frame needs its time.
    punch: bool,
    /// Seconds of delay the devices do not report.
    hidden: f64,
    aligned: bool,
}

/// `at`, moved by a number of seconds that can be negative.
fn moved(at: Instant, seconds: f64) -> Instant {
    let by = Duration::from_secs_f64(seconds.abs().min(3600.));
    if seconds < 0. {
        at.checked_sub(by).unwrap_or(at)
    } else {
        at + by
    }
}
fn routed<T: SizedSample>(data: &[T], route: Route) -> Frame
where
    f32: FromSample<T>,
{
    let sample = |i: usize| {
        let x = f32::from_sample_(data[i]);
        if x.is_finite() { x.clamp(-1., 1.) } else { 0. }
    };
    let l = sample(route.first);
    [
        l,
        if route.stereo {
            sample(route.first + 1)
        } else {
            l
        },
    ]
}
impl Sink {
    fn receive<T: SizedSample>(&mut self, buf: &[T], first: impl FnOnce() -> Instant)
    where
        f32: FromSample<T>,
    {
        let state = &self.state;
        let mode = state.mode.load(Relaxed);
        if mode >= STOP || buf.is_empty() || state.overflow.load(Relaxed) {
            return;
        }
        state.callbacks.fetch_add(1, Relaxed);
        let (width, routes) = (self.width, &self.routes);
        let lines = routes.len();
        let length = buf.len() / width;
        if let Some(heard) = &mut self.heard {
            for data in buf.chunks_exact(width) {
                let mut mix = [0.; 2];
                for route in routes {
                    let frame = routed(data, *route);
                    mix = [mix[0] + frame[0], mix[1] + frame[1]];
                }
                // A full queue means nobody is listening.
                if heard.push(mix).is_err() {
                    break;
                }
            }
        }
        let mut peak = 0.0_f32;
        let mut frames = (0..length * lines).map(|i| {
            let [l, r] = routed(&buf[i / lines * width..][..width], routes[i % lines]);
            peak = peak.max(l.abs()).max(r.abs());
            [l, r]
        });
        if mode == CHECK {
            frames.for_each(drop);
        } else {
            let (skip, pad) = if self.aligned {
                (0, 0)
            } else if let Some(out) = &self.playback {
                let Some(time) = out.time() else {
                    return;
                };
                alignment(
                    first(),
                    moved(
                        time,
                        state.delay.load(Relaxed) as f64 / self.rate as f64 + self.hidden,
                    ),
                    self.rate,
                )
            } else {
                if self.punch {
                    let at = moved(first(), -self.hidden);
                    let ns = at.saturating_duration_since(state.clock).as_nanos();
                    state.began.store((ns as u64).max(1), Relaxed);
                }
                (0, 0)
            };
            if skip >= length {
                return;
            }
            self.aligned = true;
            let seen = state.frames.load(Relaxed);
            let count = (length - skip + pad).min(self.limit - seen);
            if count == 0 {
                return;
            }
            let Ok(chunk) = self.tx.write_chunk_uninit(count * lines) else {
                // Preserve all contiguous audio before a dropout.
                state.overflow.store(true, Relaxed);
                return;
            };
            chunk.fill_from_iter(
                std::iter::repeat_n([0.; 2], pad * lines).chain(frames.by_ref().skip(skip * lines)),
            );
            state.frames.store(seen + count, Relaxed);
        }
        // Positive finite f32 values have monotonically increasing bit patterns.
        state.peak.fetch_max(peak.to_bits(), Relaxed);
    }
}

fn stream(input: &Input, sink: Sink) -> Result<cpal::Stream> {
    fn build<T: SizedSample>(input: &Input, mut sink: Sink) -> Result<cpal::Stream>
    where
        f32: FromSample<T>,
    {
        let failed = sink.state.clone();
        let device = input.device.as_ref().context("Input unavailable")?;
        Ok(device.build_input_stream(
            &input.config.config(),
            move |data: &[T], info| {
                // Never query the clock after the first aligned input packet.
                let stamp = info.timestamp();
                let lag = stamp.callback.duration_since(&stamp.capture);
                let lag = lag.unwrap_or_default().min(Duration::from_secs(1));
                sink.state.lag.store(lag.as_micros() as u32, Relaxed);
                sink.receive(data, || {
                    let now = Instant::now();
                    now.checked_sub(lag).unwrap_or(now)
                });
            },
            move |_| failed.disconnected.store(true, Relaxed),
            None,
        )?)
    }
    match input.config.sample_format() {
        SampleFormat::F32 => build::<f32>(input, sink),
        SampleFormat::F64 => build::<f64>(input, sink),
        SampleFormat::I16 => build::<i16>(input, sink),
        SampleFormat::I24 => build::<cpal::I24>(input, sink),
        SampleFormat::I32 => build::<i32>(input, sink),
        SampleFormat::U16 => build::<u16>(input, sink),
        SampleFormat::U32 => build::<u32>(input, sink),
        SampleFormat::I8 => build::<i8>(input, sink),
        SampleFormat::U8 => build::<u8>(input, sink),
        SampleFormat::I64 => build::<i64>(input, sink),
        SampleFormat::U64 => build::<u64>(input, sink),
        _ => bail!("Choose an input with a supported PCM format."),
    }
}

fn drain<W: Write + std::io::Seek>(
    rx: &mut rtrb::Consumer<Frame>,
    wavs: &mut [hound::WavWriter<W>],
    routes: &[Route],
) -> Result<()> {
    let count = rx.slots() - rx.slots() % routes.len();
    if count != 0 {
        for (i, frame) in rx.read_chunk(count)?.into_iter().enumerate() {
            let line = i % routes.len();
            let wav = &mut wavs[line];
            for value in &frame[..routes[line].channels()] {
                wav.write_sample((value * 8_388_608.).round().min(8_388_607.) as i32)?;
            }
        }
    }
    Ok(())
}

fn spec(rate: u32, route: Route) -> hound::WavSpec {
    hound::WavSpec {
        channels: route.channels() as u16,
        sample_rate: rate,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    }
}

fn run(
    input: Input,
    routes: Vec<Route>,
    limit: usize,
    playback: Option<audio::PlaybackStart>,
    hidden: f64,
    heard: Option<rtrb::Producer<Frame>>,
    state: Arc<State>,
) -> Result<Option<Take>> {
    let rate = input.config.sample_rate().0;
    let width = input.config.channels() as usize;
    let (tx, rx) = rtrb::RingBuffer::new(rate as usize * routes.len());
    let sink = Sink {
        state: state.clone(),
        tx,
        rate,
        limit,
        width,
        routes: routes.clone(),
        heard,
        punch: playback.is_none(),
        hidden,
        playback,
        aligned: false,
    };
    if state.mode.load(Relaxed) >= STOP {
        return Ok(None);
    }
    let stream = stream(&input, sink)
        .context("Cannot open this input. Check microphone access and device settings")?;
    if state.mode.load(Relaxed) >= STOP {
        return Ok(None);
    }
    stream.play().context("Could not start the input")?;
    collect(stream, rx, &routes, rate, limit, &state)
}

fn collect<S>(
    stream: S,
    mut rx: rtrb::Consumer<Frame>,
    routes: &[Route],
    rate: u32,
    limit: usize,
    state: &State,
) -> Result<Option<Take>> {
    let mut bytes = vec![Vec::new(); routes.len()];
    let mut wavs = bytes
        .iter_mut()
        .zip(routes)
        .map(|(bytes, route)| hound::WavWriter::new(Cursor::new(bytes), spec(rate, *route)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut last_activity = Instant::now();
    let mut last_progress = 0;
    let mut waiting = None::<Instant>;
    let notice = loop {
        let mode = state.mode.load(Relaxed);
        if mode == DISCARD {
            return Ok(None);
        }
        if mode == STOP {
            break None;
        }
        if state.disconnected.load(Relaxed) {
            break Some("Input disconnected.");
        }
        if state.overflow.load(Relaxed) {
            break Some("Input overrun.");
        }
        if state.frames.load(Relaxed) >= limit {
            break Some("Recording limit reached.");
        }
        let progress = if mode == CHECK
            || (state.delay.load(Relaxed) > 0 && state.frames.load(Relaxed) == 0)
        {
            state.callbacks.load(Relaxed)
        } else {
            state.frames.load(Relaxed)
        };
        // Input still arrives when the speakers have gone, so a take that waits
        // for the count-in has to give up by the clock.
        let delay = state.delay.load(Relaxed) as f64 / f64::from(rate);
        if mode != CHECK && delay > 0. && state.frames.load(Relaxed) == 0 {
            let since = waiting.get_or_insert_with(Instant::now).elapsed();
            if since.as_secs_f64() > delay + 8. {
                break Some("Playback did not start. Check the output device.");
            }
        }
        if progress != last_progress {
            last_activity = Instant::now();
            last_progress = progress;
        } else if last_activity.elapsed() > Duration::from_secs(8) {
            break Some("Audio stalled. Check input and playback devices.");
        }
        drain(&mut rx, &mut wavs, routes)?;
        thread::sleep(Duration::from_millis(8));
    };
    drop(stream);
    drain(&mut rx, &mut wavs, routes)?;
    let n = wavs[0].duration();
    for wav in wavs {
        wav.finalize()?;
    }
    if n == 0 {
        if let Some(reason) = notice {
            bail!("{reason} No audio was captured.");
        }
        return Ok(None);
    }
    let samples = bytes
        .into_iter()
        .map(|bytes| {
            let sample = files::Sample::decode(bytes, limit)?;
            Ok(sample.lossless_compress().unwrap_or(sample))
        })
        .collect::<Result<_>>()?;
    Ok(Some(Take { samples, notice }))
}

/// A take without a microphone, for tests and pictures.
impl Capture {
    pub(super) fn simulated() -> (Self, mpsc::Sender<Result<Option<Take>>>) {
        let state = Arc::new(State::default());
        state.mode.store(RECORD, Relaxed);
        state.callbacks.store(3, Relaxed);
        state.frames.store(48_000, Relaxed);
        state.peak.store(0.52f32.to_bits(), Relaxed);
        let (tx, result) = mpsc::channel();
        (
            Self {
                state,
                result,
                rate: 48_000,
                limit: files::MAX_FRAMES,
                needs_playback: false,
                playing: false,
            },
            tx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink(
        width: usize,
        route: Route,
        limit: usize,
        capacity: usize,
    ) -> (Sink, rtrb::Consumer<Frame>) {
        let (tx, rx) = rtrb::RingBuffer::new(capacity);
        let routes = vec![route];
        let sink = Sink {
            state: Arc::new(State::default()),
            tx,
            rate: 48_000,
            limit,
            width,
            routes,
            heard: None,
            playback: None,
            punch: false,
            hidden: 0.,
            aligned: false,
        };
        (sink, rx)
    }

    #[test]
    fn channel_routing_meter_only_arm_and_stop_respect_capture_bounds() -> Result<()> {
        let (mut sink, mut rx) = sink(
            4,
            Route {
                first: 1,
                stereo: true,
            },
            3,
            4,
        );
        let now = Instant::now;
        sink.receive(&[0.1, 0.25, -0.75, 0.9], now);
        assert_eq!(rx.slots(), 0);
        assert_eq!(f32::from_bits(sink.state.peak.swap(0, Relaxed)), 0.75);
        sink.state.mode.store(RECORD, Relaxed);
        sink.receive(&[0., 0.25, -0.75, 0., 0., 1.1, f32::NAN, 0.], now);
        sink.receive(&[0i16, -16384, 8192, 0, 0, 1, 2, 3], now);
        assert_eq!(sink.state.frames.load(Relaxed), 3);
        assert_eq!(f32::from_bits(sink.state.peak.load(Relaxed)), 1.);
        assert_eq!(rx.slots(), 3);
        let mut bytes = Vec::new();
        let form = spec(sink.rate, sink.routes[0]);
        let mut wavs = [hound::WavWriter::new(Cursor::new(&mut bytes), form)?];
        drain(&mut rx, &mut wavs, &sink.routes)?;
        for wav in wavs {
            wav.finalize()?;
        }
        let sample = files::Sample::decode(bytes, 3)?;
        assert_eq!(sample.frames[0], [0.25, -0.75]);
        assert!(sample.frames[1][0] >= 0.99999);
        assert_eq!(sample.frames[1][1], 0.);
        assert_eq!(sample.frames[2], [-0.5, 0.25]);
        sink.state.mode.store(STOP, Relaxed);
        sink.receive(&[0i16; 12], now);
        assert_eq!(rx.slots(), 0);
        Ok(())
    }

    #[test]
    fn mono_overrun_preserves_only_contiguous_frames() {
        let (mut sink, mut rx) = sink(
            2,
            Route {
                first: 1,
                stereo: false,
            },
            100,
            2,
        );
        sink.state.mode.store(RECORD, Relaxed);
        let now = Instant::now;
        sink.receive(&[0u16, 16384], now);
        sink.receive(&[0u16; 4], now);
        assert!(sink.state.overflow.load(Relaxed));
        assert_eq!(rx.pop().unwrap(), [-0.5; 2]);
        sink.receive(&[0u16; 2], now);
        assert_eq!(rx.slots(), 0);
    }

    #[test]
    fn a_guitar_and_a_voice_become_two_takes_that_start_together() -> Result<()> {
        let voice = Route::default();
        let guitar = Route {
            first: 2,
            stereo: true,
        };
        let routes = [voice, guitar];
        let (mut input, _) = sink(4, voice, 8, 1);
        let (tx, rx) = rtrb::RingBuffer::new(16);
        let (heard, mut ears) = rtrb::RingBuffer::new(16);
        (input.tx, input.heard) = (tx, Some(heard));
        (input.routes, input.punch) = (routes.to_vec(), true);
        let state = input.state.clone();
        state.mode.store(RECORD, Relaxed);
        let at = Instant::now();
        input.receive(&[0.25f32, 9., 0.5, -0.5, 0.125, 9., 0., 0.25], || at);
        assert!(state.began.load(Relaxed) > 0);
        assert_eq!(ears.pop().unwrap(), [0.75, -0.25]);
        // The time belongs to the first packet alone.
        input.receive(&[0f32; 4], || panic!("already placed"));
        state.mode.store(STOP, Relaxed);
        let take = collect(input, rx, &routes, 48_000, 8, &state)?.unwrap();
        assert_eq!(take.samples[0].frames, [[0.25; 2], [0.125; 2], [0.; 2]]);
        assert_eq!(take.samples[1].frames, [[0.5, -0.5], [0., 0.25], [0.; 2]]);
        let room = Room::available(&Project::default(), 0.)?;
        assert!(room.limit(48_000, &routes) <= room.limit(48_000, &routes[..1]) / 2);
        Ok(())
    }

    #[test]
    fn compensate_driver_latency_before_and_after_playback_onset() {
        let onset = Instant::now();
        let period = Duration::from_millis(10);
        assert_eq!(alignment(onset - period, onset, 48_000), (480, 0));
        assert_eq!(alignment(onset + period, onset, 44_100), (0, 441));
        assert_eq!(alignment(onset, onset, 192_000), (0, 0));
    }

    #[test]
    fn worker_recovers_partial_takes_and_honors_discard() -> Result<()> {
        for reason in ["limit", "disconnect", "stop", "discard", "overflow"] {
            let limit = if reason == "limit" { 3 } else { 8 };
            let route = Route::default();
            let (mut input, rx) = sink(1, route, limit, 3);
            let state = input.state.clone();
            state.mode.store(RECORD, Relaxed);
            input.receive(&[0.25f32, -0.625, 0.], || {
                panic!("no playback clock needed")
            });
            match reason {
                "disconnect" => state.disconnected.store(true, Relaxed),
                "overflow" => input.receive(&[0.5f32], Instant::now),
                "stop" => state.mode.store(STOP, Relaxed),
                "discard" => state.mode.store(DISCARD, Relaxed),
                _ => {}
            }
            let result = collect(input, rx, &[route], 48_000, limit, &state)?;
            if reason == "discard" {
                assert!(result.is_none());
            } else {
                let take = result.unwrap();
                assert_eq!(take.samples[0].frames, [[0.25; 2], [-0.625; 2], [0.; 2]]);
                assert_eq!(take.notice.is_none(), reason == "stop");
            }
        }
        Ok(())
    }

    #[test]
    fn duration_budget_respects_track_file_and_timeline_limits() -> Result<()> {
        let mut p = Project {
            bpm: 120.,
            ..Default::default()
        };
        let mono = Route::default();
        let stereo = Route {
            first: 0,
            stereo: true,
        };
        let room = Room::available(&p, 0.)?;
        assert_eq!(
            room.limit(48_000, &[mono]),
            files::MAX_FRAMES.min((files::MAX_FILE as usize / 2 - 68) / 3)
        );
        assert_eq!(
            room.limit(48_000, &[stereo]),
            (files::MAX_FILE as usize / 2 - 68) / 6
        );
        assert_eq!(
            Room::available(&p, MAX_BEATS - 1.)?.limit(48_000, &[mono]),
            24_000
        );
        assert!(Room::available(&p, MAX_BEATS).is_err());
        p.tracks = (0..MAX_TRACKS)
            .map(|_| Track::new("a", Sound::Audio))
            .collect();
        assert!(Room::available(&p, 0.).is_err());
        // Two inputs need two tracks, and two clips.
        p.tracks.pop();
        assert!(Room::holds(&p, 1).is_ok() && Room::holds(&p, 2).is_err());
        p.tracks.truncate(1);
        p.tracks[0].clips = vec![Clip::new("a", 0., 1.); 4095].into();
        assert!(Room::holds(&p, 1).is_ok() && Room::holds(&p, 2).is_err());
        Ok(())
    }
}
