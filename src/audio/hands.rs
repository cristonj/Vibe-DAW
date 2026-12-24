//! An instrument under the player's hands. A plugged-in keyboard feeds this
//! thread straight from its driver, and sound leaves as soon as the device asks
//! for it. The song's own player works further ahead, so the two stay apart.
use super::*;
use crate::{model::Control as Lane, plugins::QUANTUM};
use vst3_host::{MidiChannel, MidiEvent};

/// A note plays until it is let go. Its pitch is laid down this far ahead.
const AHEAD: f32 = 1.;
const FOREVER: u64 = u64::MAX / 4;

enum Message {
    Instrument(Option<Box<Project>>),
    Midi([u8; 3]),
    Tap(u8, u8),
}
/// Where a MIDI driver leaves its messages.
#[derive(Clone)]
pub struct Touch {
    tx: mpsc::Sender<Message>,
    thread: thread::Thread,
}
impl Touch {
    pub fn play(&self, message: [u8; 3]) {
        self.send(Message::Midi(message));
    }
    /// A short note that lets go by itself.
    pub fn tap(&self, pitch: u8, velocity: u8) {
        self.send(Message::Tap(pitch, velocity));
    }
    fn send(&self, message: Message) {
        if self.tx.send(message).is_ok() {
            self.thread.unpark();
        }
    }
}
#[derive(Default)]
struct Gauge {
    period: AtomicU32,
    failed: AtomicBool,
}
pub struct Hands {
    _stream: cpal::Stream,
    touch: Touch,
    gauge: Arc<Gauge>,
}
impl Hands {
    pub fn open() -> Result<Self> {
        let device = devices::output()?;
        let cfg = device.default_output_config()?;
        let rate = cfg.sample_rate().0;
        let gauge = Arc::new(Gauge::default());
        let (send, recv) = rtrb::RingBuffer::new(rate as usize / 4);
        let (tx, rx) = mpsc::channel();
        let shared = gauge.clone();
        let worker = thread::Builder::new()
            .name("Vibe hands".into())
            .spawn(move || work(send, rx, shared, rate))?;
        let touch = Touch {
            tx,
            thread: worker.thread().clone(),
        };
        let config = cfg.config();
        let wake = touch.thread.clone();
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => output::<f32>(&device, &config, recv, gauge.clone(), wake),
            SampleFormat::I16 => output::<i16>(&device, &config, recv, gauge.clone(), wake),
            SampleFormat::U16 => output::<u16>(&device, &config, recv, gauge.clone(), wake),
            SampleFormat::I32 => output::<i32>(&device, &config, recv, gauge.clone(), wake),
            SampleFormat::I24 => output::<cpal::I24>(&device, &config, recv, gauge.clone(), wake),
            SampleFormat::U32 => output::<u32>(&device, &config, recv, gauge.clone(), wake),
            SampleFormat::F64 => output::<f64>(&device, &config, recv, gauge.clone(), wake),
            _ => bail!("Unsupported audio device format"),
        }?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            touch,
            gauge,
        })
    }
    pub fn touch(&self) -> Touch {
        self.touch.clone()
    }
    /// Play through this track's instrument and effects from now on.
    pub fn hold(&self, instrument: Option<Project>) {
        let message = Message::Instrument(instrument.map(Box::new));
        if self.touch.tx.send(message).is_ok() {
            self.touch.thread.unpark();
        }
    }
    pub fn failed(&self) -> bool {
        self.gauge.failed.load(Relaxed)
    }
}
/// One track by itself, without the music on it.
pub fn instrument(p: &Project, track: usize) -> Option<Project> {
    let t = p.tracks.get(track)?;
    if t.frozen.is_some() {
        return None;
    }
    voice(p, track)
}
/// The same for hearing a written note, which a frozen track can do too.
pub fn voice(p: &Project, track: usize) -> Option<Project> {
    let t = p.tracks.get(track)?;
    if t.bus || t.sound == Sound::Audio {
        return None;
    }
    let mut t = t.clone();
    t.frozen = None;
    t.clips = Default::default();
    t.automation = Default::default();
    t.routing = Default::default();
    (t.mute, t.solo, t.disabled) = (false, false, false);
    Some(Project {
        bpm: p.clock().bpm_at(0.) as f32,
        tracks: vec![t],
        samples: p.samples.clone(),
        master_db: p.master_db,
        ..Default::default()
    })
}

fn output<T: SizedSample + FromSample<f32> + 'static>(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    mut rx: rtrb::Consumer<Frame>,
    gauge: Arc<Gauge>,
    wake: thread::Thread,
) -> Result<cpal::Stream> {
    let channels = cfg.channels as usize;
    let fail = gauge.clone();
    let mut mute = Mute::new(cfg.sample_rate.0);
    Ok(device.build_output_stream(
        cfg,
        move |buf: &mut [T], _| {
            gauge
                .period
                .store((buf.len() / channels.max(1)) as u32, Relaxed);
            for out in buf.chunks_mut(channels) {
                let pair = rx.pop().unwrap_or_default();
                for (i, s) in out.iter_mut().enumerate() {
                    *s = T::from_sample(if channels == 1 {
                        (pair[0] + pair[1]) * 0.5
                    } else {
                        pair.get(i).copied().unwrap_or(0.)
                    });
                }
            }
            mute.apply(buf, channels, muted());
            wake.unpark();
        },
        move |_| fail.failed.store(true, Relaxed),
        None,
    )?)
}
fn work(mut out: rtrb::Producer<Frame>, rx: mpsc::Receiver<Message>, gauge: Arc<Gauge>, rate: u32) {
    #[cfg(windows)]
    let _priority = live::AudioTask::register();
    #[cfg(target_os = "macos")]
    mac_timing::playback();
    #[cfg(target_os = "linux")]
    linux_timing::playback();
    let mut board: Option<Board> = None;
    while !out.is_abandoned() {
        loop {
            match rx.try_recv() {
                Ok(Message::Instrument(p)) => board = p.map(|p| Board::new(*p, rate)),
                Ok(Message::Midi(m)) => {
                    if let Some(b) = &mut board {
                        b.midi(m);
                    }
                }
                Ok(Message::Tap(pitch, velocity)) => {
                    if let Some(b) = &mut board {
                        b.tap(pitch, velocity);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        // One device period is always ready, and no more, so a key is heard soon.
        let target = gauge.period.load(Relaxed) as usize + QUANTUM;
        let queued = out.buffer().capacity() - out.slots();
        match &mut board {
            Some(b) if queued < target.min(out.buffer().capacity() - QUANTUM) => {
                for frame in b.block() {
                    let _ = out.push(frame);
                }
            }
            _ => thread::park_timeout(Duration::from_millis(20)),
        }
    }
}

struct Held {
    pitch: u8,
    /// Kept by the pedal after the key came up.
    pedal: bool,
}
/// The instrument, the keys that are down and where the wheels and pedals are.
struct Board {
    song: Project,
    clock: Clock,
    channel: Channel,
    master: f32,
    rate: u32,
    now: u64,
    held: Vec<Held>,
    /// Notes that let go at this frame.
    taps: Vec<(u64, u8)>,
    pedal: bool,
    lanes: Lanes,
    plugin: bool,
}
#[derive(Clone, Copy)]
struct Lanes {
    bend: f32,
    vibrato: f32,
    volume: f32,
    expression: f32,
    pressure: f32,
}
impl Lanes {
    fn gain(&self) -> f32 {
        self.volume * self.expression * (1. + 0.5 * self.pressure)
    }
}
impl Board {
    fn new(song: Project, rate: u32) -> Self {
        let clock = song.clock();
        let t = &song.tracks[0];
        let mut channel = Channel::new(t, &song, rate, clock.clone(), true, None);
        channel.seek(0, true);
        Self {
            plugin: t.inserts.iter().any(|s| s.instrument && !s.bypass),
            master: db(song.master_db),
            clock,
            channel,
            song,
            rate,
            now: 0,
            held: vec![],
            taps: vec![],
            pedal: false,
            lanes: Lanes {
                bend: 0.,
                vibrato: 0.,
                volume: 1.,
                expression: 1.,
                pressure: 0.,
            },
        }
    }
    fn midi(&mut self, [status, a, b]: [u8; 3]) {
        let (a, b) = (a.min(127), b.min(127));
        let unit = |v: u8| f32::from(v) / 127.;
        match status >> 4 {
            9 if b > 0 => {
                self.release(a);
                self.held.retain(|h| h.pitch != a);
                self.strike(a, b);
                self.held.push(Held {
                    pitch: a,
                    pedal: false,
                });
                return;
            }
            8 | 9 => {
                if self.pedal && !self.plugin {
                    for h in self.held.iter_mut().filter(|h| h.pitch == a) {
                        h.pedal = true;
                    }
                } else {
                    self.release(a);
                    self.held.retain(|h| h.pitch != a);
                }
                return;
            }
            11 => {
                match a {
                    1 => self.lanes.vibrato = unit(b),
                    7 => self.lanes.volume = unit(b),
                    11 => self.lanes.expression = unit(b),
                    64 => {
                        self.pedal = b >= 64;
                        if !self.pedal {
                            for h in std::mem::take(&mut self.held) {
                                if h.pedal {
                                    self.release(h.pitch);
                                } else {
                                    self.held.push(h);
                                }
                            }
                        }
                    }
                    120 | 123 => {
                        for h in std::mem::take(&mut self.held) {
                            self.release(h.pitch);
                        }
                    }
                    _ => {}
                }
                self.control(
                    match a {
                        1 => Lane::Modulation,
                        11 => Lane::Expression,
                        64 => Lane::Sustain,
                        _ => Lane::Cc(a),
                    },
                    unit(b),
                );
            }
            13 => {
                self.lanes.pressure = unit(a);
                self.control(Lane::Pressure, unit(a));
            }
            14 => {
                let wheel = (i32::from(b) * 128 + i32::from(a) - 8192) as f32 / 4096.;
                self.lanes.bend = wheel;
                self.control(Lane::PitchBend, wheel);
            }
            _ => return,
        }
        self.steer();
    }
    fn tap(&mut self, pitch: u8, velocity: u8) {
        self.taps.retain(|t| t.1 != pitch);
        self.midi([0x90, pitch, velocity.clamp(1, 127)]);
        self.taps.push((self.now + u64::from(self.rate) / 3, pitch));
    }
    /// The first frame the instrument has not worked on yet.
    fn next(&self) -> u64 {
        self.channel
            .rack
            .as_ref()
            .map_or(self.now, |r| r.next().max(self.now))
    }
    fn add(&mut self, mut event: Event) {
        event.through = u64::MAX;
        let end = event.end - event.start;
        event.start = self.next();
        event.end = event.start.saturating_add(end);
        self.channel.events.push(event);
    }
    fn control(&mut self, control: Lane, value: f32) {
        if !self.plugin {
            return;
        }
        let mut c = Clip::new("", 0., 1.);
        c.controls.push(ControlPoint {
            control,
            beat: 0.,
            value,
            glide: false,
        });
        let mut events = vec![];
        rack::controls(&mut events, &c, &performance::Index::new(&c), &|_| 0);
        events.into_iter().for_each(|e| self.add(e));
    }
    fn plugin_note(&mut self, pitch: u8, velocity: u8) {
        let channel = MidiChannel::Ch1;
        let midi = Some(rack::Signal::Midi(if velocity > 0 {
            MidiEvent::NoteOn {
                channel,
                note: pitch,
                velocity,
            }
        } else {
            MidiEvent::NoteOff {
                channel,
                note: pitch,
                velocity: 0,
            }
        }));
        self.add(Event {
            performance: None,
            touch: None,
            midi,
            beat: 0.,
            start: 0,
            end: 1,
            pitch,
            hz: 0.,
            velocity: 0.,
            recording: None,
            through: 0,
        });
    }
    fn strike(&mut self, pitch: u8, velocity: u8) {
        if self.plugin {
            return self.plugin_note(pitch, velocity);
        }
        let t = &self.song.tracks[0];
        let mut c = Clip::new("", 0., 64.);
        // Half a second is enough to choose the recordings. `steer` goes on from there.
        let beats = self.clock.beat(0.5) as f32;
        c.notes
            .push(Note::new(pitch, 0., beats, f32::from(velocity) / 127.));
        // Any control asks for a pitch that can change while the note sounds.
        c.controls.push(ControlPoint {
            control: Lane::Expression,
            beat: 0.,
            value: 1.,
            glide: false,
        });
        let mut t = t.clone();
        t.clips = vec![c].into();
        let mut events = Channel::score(&t, &self.song, self.rate, self.clock.clone(), None);
        let rings = self.rings();
        for mut e in events.drain(..) {
            if !rings {
                e.end = e.start + FOREVER;
            }
            // A closed hat stops an open one.
            if t.sound == Sound::Drums && t.sampler.is_none() && pitch == 42 {
                self.stop(46);
            }
            self.add(e);
        }
        self.steer();
    }
    /// Sounds that ignore when the key comes up.
    fn rings(&self) -> bool {
        let t = &self.song.tracks[0];
        t.sampler
            .as_ref()
            .map_or(t.sound == Sound::Drums, |s| s.one_shot)
    }
    fn release(&mut self, pitch: u8) {
        if self.plugin {
            if self.held.iter().any(|h| h.pitch == pitch) {
                self.plugin_note(pitch, 0);
            }
        } else if !self.rings() {
            self.stop(pitch);
        }
    }
    fn stop(&mut self, pitch: u8) {
        let t = &self.song.tracks[0];
        let fade = match &t.sampler {
            Some(s) if !s.one_shot => s.release.max(0.01),
            None if t.tone.is_some_and(|_| t.sound != Sound::Drums) => {
                t.tone.map_or(0., |tone| tone.release.max(0.01))
            }
            _ if t.sound == Sound::Pad => 0.24,
            _ => 0.028,
        };
        let end = self.next() + (fade * self.rate as f32) as u64;
        for e in &mut self.channel.events {
            if e.pitch == pitch && e.end > end {
                e.end = end;
            }
        }
    }
    /// Lays down the pitch and level of sounding notes from here on.
    fn steer(&mut self) {
        let ahead = (AHEAD * self.rate as f32) as u64;
        let now = self.next();
        for e in &mut self.channel.events {
            if e.end > now
                && let Some(p) = &mut e.performance
            {
                p.steer(
                    now.saturating_sub(e.start),
                    ahead,
                    self.rate,
                    [self.lanes.bend, self.lanes.vibrato],
                    self.lanes.gain(),
                );
            }
        }
    }
    fn block(&mut self) -> [Frame; QUANTUM] {
        while let Some(i) = self.taps.iter().position(|t| t.0 <= self.now) {
            let (_, pitch) = self.taps.swap_remove(i);
            self.midi([0x80, pitch, 0]);
        }
        let wanted = self.rate as u64 / 2;
        let now = self.next();
        if self.channel.events.iter().any(|e| {
            e.end > now
                && e.performance
                    .as_ref()
                    .is_some_and(|p| p.known() < now.saturating_sub(e.start) + wanted)
        }) {
            self.steer();
        }
        self.channel.forget(self.now);
        std::array::from_fn(|_| {
            let f = self.channel.frame(self.now, f64::from(self.rate), [0.; 2]);
            self.now += 1;
            f.map(|v| v * self.master)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn board(change: impl FnOnce(&mut Track)) -> Board {
        let mut t = Track::new("Keys", Sound::Keys);
        change(&mut t);
        let p = Project {
            tracks: vec![t],
            ..Default::default()
        };
        Board::new(instrument(&p, 0).unwrap(), 48000)
    }
    fn hear(b: &mut Board, seconds: f32) -> Vec<Frame> {
        let blocks = (seconds * b.rate as f32) as usize / QUANTUM;
        (0..blocks).flat_map(|_| b.block()).collect()
    }
    fn peak(x: &[Frame]) -> f32 {
        x.iter().fold(0., |a, f| a.max(f[0].abs()))
    }
    /// Rising crossings of zero in a second.
    fn pitch(x: &[Frame]) -> f32 {
        let n = x.windows(2).filter(|w| w[0][0] < 0. && w[1][0] >= 0.);
        n.count() as f32 * 48000. / x.len() as f32
    }

    #[test]
    fn a_key_sounds_at_once_holds_and_fades_when_let_go() {
        let mut b = board(|t| t.sound = Sound::Pad);
        assert_eq!(peak(&hear(&mut b, 0.1)), 0.);
        b.midi([0x90, 57, 100]);
        assert!(peak(&hear(&mut b, 0.02)) > 0.);
        // Longer than the pitch is laid down ahead.
        assert!(peak(&hear(&mut b, 3.)) > 0.05);
        assert!(peak(&hear(&mut b, 0.1)) > 0.05);
        b.midi([0x80, 57, 0]);
        let tail = hear(&mut b, 0.5);
        let step = tail
            .windows(2)
            .fold(0f32, |a, w| a.max((w[1][0] - w[0][0]).abs()));
        assert!(step < 0.05, "a click of {step}");
        assert_eq!(peak(&hear(&mut b, 0.1)), 0.);
        assert!(b.channel.events.is_empty());
    }
    #[test]
    fn the_pedal_keeps_notes_until_it_comes_up() {
        let mut b = board(|t| t.sound = Sound::Pad);
        for m in [[0xb0, 64, 127], [0x90, 60, 90], [0x80, 60, 0]] {
            b.midi(m);
        }
        hear(&mut b, 0.5);
        assert!(peak(&hear(&mut b, 0.2)) > 0.02);
        b.midi([0xb0, 64, 0]);
        hear(&mut b, 0.4);
        assert_eq!(peak(&hear(&mut b, 0.1)), 0.);
    }
    #[test]
    fn the_wheel_bends_a_sounding_note_without_a_click() {
        let mut b = board(|t| t.sound = Sound::Bass);
        b.midi([0x90, 69, 100]);
        hear(&mut b, 0.05);
        let before = hear(&mut b, 0.5);
        assert!((pitch(&before) - 440.).abs() < 5., "{}", pitch(&before));
        b.midi([0xe0, 0, 96]);
        let after = hear(&mut b, 0.5);
        assert!((pitch(&after) - 466.2).abs() < 5., "{}", pitch(&after));
        let jump = (after[0][0] - before.last().unwrap()[0]).abs();
        assert!(jump < 0.06, "a click of {jump}");
    }
    #[test]
    fn a_drum_rings_on_after_the_pad_is_let_go() {
        let mut b = board(|t| t.sound = Sound::Drums);
        b.midi([0x99, 36, 120]);
        b.midi([0x89, 36, 0]);
        hear(&mut b, 0.05);
        assert!(peak(&hear(&mut b, 0.1)) > 0.05);
    }

    fn loudest(frames: &[Frame]) -> f32 {
        frames.iter().map(|f| f[0].abs()).fold(0., f32::max)
    }
    #[test]
    fn taps_keep_ghost_and_accent_levels_and_let_go() {
        let peak = |velocity| {
            let mut b = board(|t| t.sound = Sound::Drums);
            b.tap(38, velocity);
            loudest(&hear(&mut b, 0.1))
        };
        let ghost = peak(28);
        assert!(ghost > 0. && peak(114) > 3.5 * ghost);
        let mut b = board(|t| t.sound = Sound::Pad);
        b.tap(60, 100);
        assert!(loudest(&hear(&mut b, 0.3)) > 0.);
        assert!(b.held.len() == 1);
        hear(&mut b, 2.);
        assert!(b.held.is_empty() && b.taps.is_empty());
        assert!(loudest(&hear(&mut b, 0.2)) < 1e-4);
    }
    #[test]
    fn a_tap_on_a_sampler_track_plays_its_own_recording() {
        use crate::model::{Sampler, Zone};
        let level = 0.25;
        let sample = Sample::from_frames(vec![[level; 2]; 48000], 48000).unwrap();
        let mut t = Track::new("Bells", Sound::Keys);
        t.sampler = Some(Box::new(Sampler {
            zones: vec![Zone {
                name: String::new(),
                sample: 0,
                root: 60,
                low: 0,
                high: 127,
                velocity_low: 0.,
                velocity_high: 1.,
                start: 0.,
                end: 0.,
                gain_db: 0.,
                pan: 0.,
                tune: 0.,
                looped: None,
            }],
            ..Default::default()
        }));
        let p = Project {
            tracks: vec![t],
            samples: vec![sample],
            ..Default::default()
        };
        let mut b = Board::new(voice(&p, 0).unwrap(), 48000);
        b.tap(60, 127);
        let heard = hear(&mut b, 0.2);
        // A constant recording stays constant. The built-in keys would swing.
        let part = &heard[4800..9000];
        let (low, high) = part
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), f| (l.min(f[0]), h.max(f[0])));
        assert!(high > 0.01 && high - low < 0.02 * high, "{low} {high}");
    }
}
