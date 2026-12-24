//! Lets a musician hear what they play while it is recorded. Input goes to a
//! device stream of its own, as close behind as the devices allow. The song's
//! player works further ahead, so the two stay apart.
use super::*;

/// How soon a gap opens or closes.
const GLIDE: f32 = 0.003;
/// Spare input kept ready, and the most of it, in seconds.
const SPARE: f32 = 0.002;
const MOST: f32 = 0.04;

/// Input on its way to the ears. The input and output clocks are never quite
/// the same, so it is read a little faster or slower to stay just behind.
struct Listening {
    rx: rtrb::Consumer<Frame>,
    rates: [f32; 2],
    at: f64,
    pair: [Frame; 2],
    gain: f32,
    ready: bool,
    spare: f32,
    speed: f64,
    /// The least left in the queue lately, and for how many frames.
    low: usize,
    since: usize,
}
impl Listening {
    fn new(rx: rtrb::Consumer<Frame>, from: u32, to: u32) -> Self {
        Self {
            rx,
            rates: [from as f32, to as f32],
            at: 0.,
            pair: [[0.; 2]; 2],
            gain: 0.,
            ready: false,
            spare: SPARE,
            speed: 1.,
            low: usize::MAX,
            since: 0,
        }
    }
    fn skip(&mut self, frames: usize) {
        if let Ok(chunk) = self.rx.read_chunk(frames.min(self.rx.slots())) {
            chunk.commit_all();
        }
    }
    fn fill(&mut self, out: &mut [Frame]) {
        let [from, to] = self.rates;
        let step = f64::from(from) / f64::from(to);
        let glide = 1. / (to * GLIDE);
        let spare = (self.spare * from) as usize;
        if !self.ready {
            let need = (out.len() as f64 * step).ceil() as usize + 2 + spare;
            if let Some(extra) = self.rx.slots().checked_sub(need) {
                self.skip(extra);
                self.ready = true;
                (self.at, self.speed) = (2., 1.);
                (self.low, self.since) = (usize::MAX, 0);
            }
        }
        for o in out.iter_mut() {
            while self.ready && self.at >= 1. {
                match self.rx.pop() {
                    Ok(frame) => {
                        self.pair = [self.pair[1], frame];
                        self.at -= 1.;
                    }
                    Err(_) => {
                        // Ran dry. Hold the last frame while it fades, and keep more ready.
                        self.pair[0] = self.pair[1];
                        (self.ready, self.at) = (false, 0.);
                        self.spare = (self.spare + 0.004).min(MOST);
                    }
                }
            }
            self.gain = if self.ready {
                (self.gain + glide).min(1.)
            } else {
                (self.gain - glide).max(0.)
            };
            let t = self.at as f32;
            let [a, b] = self.pair;
            *o = [0, 1].map(|k| (a[k] + (b[k] - a[k]) * t) * self.gain);
            if self.ready {
                self.at += step * self.speed;
            }
        }
        if !self.ready {
            return;
        }
        self.low = self.low.min(self.rx.slots());
        self.since += out.len();
        if self.since as f32 >= to * 0.25 {
            let over = (self.low as f32 - self.spare * from) / from;
            if over > 0.03 {
                // Something held the output up. Catch up at once.
                self.skip((over * from) as usize);
            }
            self.speed = 1. + f64::from((over * 2.).clamp(-0.004, 0.004));
            (self.low, self.since) = (usize::MAX, 0);
        }
    }
    /// How long the newest input still waits, in seconds.
    fn waiting(&self) -> f32 {
        self.rx.slots() as f32 / self.rates[0]
    }
}

#[derive(Default)]
struct Gauge {
    behind: AtomicU32,
    failed: AtomicBool,
}
pub struct Ears {
    _stream: cpal::Stream,
    gauge: Arc<Gauge>,
}
impl Ears {
    /// Opens the output for input at `rate`. What is pushed is heard.
    pub fn open(rate: u32) -> Result<(rtrb::Producer<Frame>, Self)> {
        let out = devices::output()?;
        let (tx, rx) = rtrb::RingBuffer::new(rate as usize / 4);
        let gauge = Arc::new(Gauge::default());
        let hearing = Listening::new(rx, rate, out.config.sample_rate.0);
        let stream = match out.format {
            SampleFormat::F32 => stream::<f32>(&out, hearing, gauge.clone()),
            SampleFormat::I16 => stream::<i16>(&out, hearing, gauge.clone()),
            SampleFormat::U16 => stream::<u16>(&out, hearing, gauge.clone()),
            SampleFormat::I32 => stream::<i32>(&out, hearing, gauge.clone()),
            SampleFormat::I24 => stream::<cpal::I24>(&out, hearing, gauge.clone()),
            SampleFormat::U32 => stream::<u32>(&out, hearing, gauge.clone()),
            SampleFormat::F64 => stream::<f64>(&out, hearing, gauge.clone()),
            _ => bail!("Unsupported audio device format"),
        }?;
        stream.play()?;
        Ok((
            tx,
            Self {
                _stream: stream,
                gauge,
            },
        ))
    }
    /// How far the output is behind the input's callback, in seconds.
    pub fn behind(&self) -> f32 {
        f32::from_bits(self.gauge.behind.load(Relaxed))
    }
    pub fn failed(&self) -> bool {
        self.gauge.failed.load(Relaxed)
    }
}
fn stream<T: SizedSample + FromSample<f32> + 'static>(
    out: &devices::Opened,
    mut hearing: Listening,
    gauge: Arc<Gauge>,
) -> Result<cpal::Stream> {
    let channels = out.config.channels as usize;
    let rate = out.config.sample_rate.0;
    let pair = out.pair;
    let mut mute = Mute::new(rate);
    let fail = gauge.clone();
    let mut whole = 0;
    // Longer than any device asks for at once. Larger requests go in parts.
    let mut block = vec![[0.; 2]; 4096];
    Ok(out.device.build_output_stream(
        &out.config,
        move |buf: &mut [T], info: &cpal::OutputCallbackInfo| {
            let frames = buf.len() / channels;
            whole = whole.max(frames);
            let ahead = if cfg!(windows) {
                (whole - frames) as f32 / rate as f32
            } else {
                let t = info.timestamp();
                let ahead = t.playback.duration_since(&t.callback);
                ahead.unwrap_or_default().as_secs_f32()
            };
            for part in buf.chunks_mut(block.len() * channels) {
                let block = &mut block[..part.len() / channels];
                hearing.fill(block);
                for (frame, v) in part.chunks_mut(channels).zip(block) {
                    devices::place(frame, *v, pair);
                }
            }
            let behind = hearing.waiting() + ahead;
            gauge.behind.store(behind.to_bits(), Relaxed);
            mute.apply(buf, channels, muted());
        },
        move |_| fail.failed.store(true, Relaxed),
        None,
    )?)
}

#[test]
fn listening_keeps_up_with_another_clock_without_gaps_or_growing_delay() {
    // The microphone runs at 44.1 kHz and a little fast. Its packets come unevenly.
    for drift in [0.9995, 1., 1.0005] {
        let (mut tx, rx) = rtrb::RingBuffer::new(11_025);
        let mut ears = Listening::new(rx, 44_100, 48_000);
        let mut out = [[0.; 2]; 480];
        let (mut sent, mut heard) = (0_u64, vec![]);
        for turn in 0..3000_u64 {
            let due = ((turn / 2 * 2 + 1) as f64 * 441. * drift) as u64;
            while sent < due {
                let turns = sent as f64 * 440. / 44_100.;
                let v = (turns.fract() * std::f64::consts::TAU).sin() as f32 * 0.5;
                tx.push([v; 2]).unwrap();
                sent += 1;
            }
            ears.fill(&mut out);
            assert!(ears.waiting() < 0.06, "{} at {turn}", ears.waiting());
            heard.extend(out.iter().map(|f| f[0]));
        }
        // After it settles every step is one a 440 Hz tone can make.
        let steady = &heard[96_000..];
        let most = 0.5 * 440. / 48_000. * std::f32::consts::TAU * 1.05;
        let step = steady
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0., f32::max);
        assert!(step < most, "{drift}: {step} over {most}");
        assert!(steady.chunks(480).all(|c| c.iter().any(|v| v.abs() > 0.4)));
    }
}
#[test]
fn a_gap_in_the_input_fades_instead_of_clicking() {
    let (mut tx, rx) = rtrb::RingBuffer::new(4800);
    let mut ears = Listening::new(rx, 48_000, 48_000);
    (0..700).for_each(|_| tx.push([1.; 2]).unwrap());
    let mut out = [[0.; 2]; 1600];
    out.chunks_mut(200).for_each(|part| ears.fill(part));
    assert!(out.iter().any(|f| f[0] == 1.) && out[1599] == [0.; 2]);
    assert!(out.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 0.01));
}
