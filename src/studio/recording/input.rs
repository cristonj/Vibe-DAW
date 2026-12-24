//! Device discovery and capture live off the UI thread. The input callback
//! routes channels, meters, and publishes bounded chunks to a single consumer.
//! It never monitors the input through the speakers, allocates, or writes files.
use crate::{audio, files, model::*};
use anyhow::{Context, Result, bail, ensure};
use cpal::{
    FromSample, SampleFormat, SizedSample, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    io::{Cursor, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering::Relaxed},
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
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.name().ok());
    let mut list = Vec::new();
    for device in host.input_devices()? {
        let Ok(config) = device.default_input_config() else {
            continue;
        };
        if !(8_000..=192_000).contains(&config.sample_rate().0) || config.channels() == 0 {
            continue;
        }
        list.push(Input {
            name: device
                .name()
                .unwrap_or_else(|_| format!("Input {}", list.len() + 1)),
            config,
            device: Some(device),
        });
    }
    ensure!(
        !list.is_empty(),
        "No input found. Connect a microphone or audio interface and check microphone access in system settings."
    );
    list.sort_by_key(|d| Some(&d.name) != default.as_ref());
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
        ensure!(
            p.tracks.len() < MAX_TRACKS,
            "Remove a track to make room for a recording."
        );
        ensure!(
            p.tracks.iter().map(|t| t.clips.len()).sum::<usize>() < 4096,
            "Remove a clip before recording."
        );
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

    pub fn used_minutes(self) -> f64 {
        files::audio_minutes(self.used_frames)
    }

    pub fn limit(self, rate: u32, route: Route) -> usize {
        self.frames
            .min(self.bytes / (3 * route.channels()))
            .min((self.seconds * rate as f64) as usize)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Route {
    pub first: usize,
    pub stereo: bool,
}
impl Route {
    pub fn channels(self) -> usize {
        if self.stereo { 2 } else { 1 }
    }
    pub fn label(self) -> String {
        if self.stereo {
            format!("Stereo  {} + {}", self.first + 1, self.first + 2)
        } else {
            format!("Mono  {}", self.first + 1)
        }
    }
}

const CHECK: u8 = 0;
const RECORD: u8 = 1;
const STOP: u8 = 2;
const DISCARD: u8 = 3;

#[derive(Default)]
struct State {
    delay: AtomicUsize,
    mode: AtomicU8,
    peak: AtomicU32,
    frames: AtomicUsize,
    callbacks: AtomicUsize,
    overflow: AtomicBool,
    disconnected: AtomicBool,
}
pub(super) struct Take {
    pub sample: Arc<files::Sample>,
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
        route: Route,
        limit: usize,
        check: bool,
        playback: Option<audio::PlaybackStart>,
    ) -> Result<Self> {
        let rate = input.config.sample_rate().0;
        ensure!(
            route.first + route.channels() <= input.config.channels() as usize,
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
                let result = run(input, route, limit, playback, status);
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

type Frame = [f32; 2];
struct Sink {
    state: Arc<State>,
    tx: rtrb::Producer<Frame>,
    route: Route,
    width: usize,
    rate: u32,
    limit: usize,
    playback: Option<audio::PlaybackStart>,
    aligned: bool,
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
        let mut peak = 0.0_f32;
        let route = self.route;
        let mut frames = buf.chunks_exact(self.width).map(|data| {
            let sample = |i| {
                let x = f32::from_sample_(data[i]);
                if x.is_finite() { x.clamp(-1., 1.) } else { 0. }
            };
            let l = sample(route.first);
            let r = if route.stereo {
                sample(route.first + 1)
            } else {
                l
            };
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
                    time + std::time::Duration::from_secs_f64(
                        state.delay.load(Relaxed) as f64 / self.rate as f64,
                    ),
                    self.rate,
                )
            } else {
                (0, 0)
            };
            if skip >= frames.len() {
                return;
            }
            self.aligned = true;
            let seen = state.frames.load(Relaxed);
            let count = (frames.len() - skip + pad).min(self.limit - seen);
            if count == 0 {
                return;
            }
            let Ok(chunk) = self.tx.write_chunk_uninit(count) else {
                // Preserve all contiguous audio before a dropout.
                state.overflow.store(true, Relaxed);
                return;
            };
            chunk.fill_from_iter(
                std::iter::repeat_n([0.; 2], pad).chain(frames.by_ref().skip(skip)),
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
                sink.receive(data, || {
                    let stamp = info.timestamp();
                    let lag = stamp
                        .callback
                        .duration_since(&stamp.capture)
                        .unwrap_or_default();
                    let now = Instant::now();
                    now.checked_sub(lag.min(Duration::from_secs(1)))
                        .unwrap_or(now)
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
    wav: &mut hound::WavWriter<W>,
    channels: usize,
) -> Result<()> {
    let count = rx.slots();
    if count != 0 {
        for frame in rx.read_chunk(count)? {
            for value in &frame[..channels] {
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
    route: Route,
    limit: usize,
    playback: Option<audio::PlaybackStart>,
    state: Arc<State>,
) -> Result<Option<Take>> {
    let rate = input.config.sample_rate().0;
    let width = input.config.channels() as usize;
    let (tx, rx) = rtrb::RingBuffer::new(rate as usize);
    let sink = Sink {
        state: state.clone(),
        tx,
        rate,
        limit,
        width,
        route,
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
    collect(stream, rx, route, rate, limit, &state)
}

fn collect<S>(
    stream: S,
    mut rx: rtrb::Consumer<Frame>,
    route: Route,
    rate: u32,
    limit: usize,
    state: &State,
) -> Result<Option<Take>> {
    let mut bytes = Vec::new();
    let mut wav = hound::WavWriter::new(Cursor::new(&mut bytes), spec(rate, route))?;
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
        drain(&mut rx, &mut wav, route.channels())?;
        thread::sleep(Duration::from_millis(8));
    };
    drop(stream);
    drain(&mut rx, &mut wav, route.channels())?;
    let n = wav.duration();
    wav.finalize()?;
    if n == 0 {
        if let Some(reason) = notice {
            bail!("{reason} No audio was captured.");
        }
        return Ok(None);
    }
    let sample = files::Sample::decode(bytes, limit)?;
    let sample = sample.lossless_compress().unwrap_or(sample);
    Ok(Some(Take { sample, notice }))
}

#[cfg(test)]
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
        let sink = Sink {
            state: Arc::new(State::default()),
            tx,
            rate: 48_000,
            limit,
            width,
            route,
            playback: None,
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
        let mut wav = hound::WavWriter::new(Cursor::new(&mut bytes), spec(sink.rate, sink.route))?;
        drain(&mut rx, &mut wav, 2)?;
        wav.finalize()?;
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
            let result = collect(input, rx, route, 48_000, limit, &state)?;
            if reason == "discard" {
                assert!(result.is_none());
            } else {
                let take = result.unwrap();
                assert_eq!(take.sample.frames, [[0.25; 2], [-0.625; 2], [0.; 2]]);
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
            room.limit(48_000, mono),
            files::MAX_FRAMES.min((files::MAX_FILE as usize / 2 - 68) / 3)
        );
        assert_eq!(
            room.limit(48_000, stereo),
            (files::MAX_FILE as usize / 2 - 68) / 6
        );
        assert_eq!(
            Room::available(&p, MAX_BEATS - 1.)?.limit(48_000, mono),
            24_000
        );
        assert!(Room::available(&p, MAX_BEATS).is_err());
        p.tracks = (0..MAX_TRACKS)
            .map(|_| Track::new("a", Sound::Audio))
            .collect();
        assert!(Room::available(&p, 0.).is_err());
        Ok(())
    }
}
