//! Monitor-only control sounds. The renderer, mix meters and offline WAV
//! paths never see these samples.
use super::{AtomicU32, Frame, FromSample, Relaxed, SizedSample, TAU, noise};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feedback {
    Tick,
    SwitchOn,
    SwitchOff,
    Press,
}

pub(super) struct Trigger {
    rate: u32,
    pending: AtomicU32,
}

impl Trigger {
    pub(super) fn new(rate: u32) -> Self {
        Self {
            rate,
            pending: 0.into(),
        }
    }

    pub(super) fn fire(&self, sound: Feedback, volume: f32) {
        // A single atomic holds both fields. Coalesce gestures between
        // callbacks so a fast drag never leaves a backlog of stale ticks.
        let gain = (volume.clamp(0., 1.) * 65535.).round() as u32;
        if gain > 0 {
            self.pending.store((gain << 2) | sound as u32, Relaxed);
        }
    }
}

fn synthesize(sound: Feedback, rate: u32) -> Vec<f32> {
    use Feedback::*;
    // Two damped, inharmonic resonances and a brief noisy impact. A
    // toggle has a second contact as it seats in its new position.
    let (pitch, decay, bounce, peak) = match sound {
        Tick => (1770., 1.15, 0., 0.10),
        SwitchOn => (1140., 1.95, 4.2, 0.16),
        SwitchOff => (730., 2.05, 5.3, 0.16),
        Press => (890., 1.55, 0., 0.13),
    };
    let len = (rate as usize * 18).div_ceil(1000);
    let mut samples = Vec::with_capacity(len);
    for i in 0..len {
        let ms = i as f32 * 1000. / rate as f32;
        let strike = |t: f32, hz: f32| {
            let phase = TAU * hz * t * 0.001;
            let ring = phase.sin() + 0.55 * (phase * 2.37).sin();
            let grit = noise(i as u32) * (-2.8 * t).exp();
            (ring + grit) * (t * 6.).min(1.) * (-t / decay).exp()
        };
        let mut sample = strike(ms, pitch);
        if bounce > 0. && ms >= bounce {
            sample += 0.63 * strike(ms - bounce, pitch * 1.38);
        }
        samples.push(sample * (18. - ms).min(1.));
    }
    let max = samples.iter().fold(0_f32, |a, s| a.max(s.abs()));
    let gain = peak / max.max(f32::EPSILON);
    for sample in &mut samples {
        *sample *= gain;
    }
    samples
}

pub(super) struct Monitor {
    sounds: [Vec<f32>; 4],
    tail: Vec<f32>,
    cursor: usize,
}

impl Monitor {
    pub(super) fn new(trigger: &Trigger) -> Self {
        use Feedback::*;
        let sounds = [Tick, SwitchOn, SwitchOff, Press].map(|s| synthesize(s, trigger.rate));
        let len = sounds[0].len();
        Self {
            sounds,
            tail: vec![0.; len],
            cursor: len,
        }
    }

    pub(super) fn begin(&mut self, trigger: &Trigger) {
        // At least 6 ms between starts, so at most three sounds overlap.
        // Preserve the previous decay even on very fast retriggers.
        if trigger.pending.load(Relaxed) == 0 || self.cursor < self.tail.len().div_ceil(3) {
            return;
        }
        let event = trigger.pending.swap(0, Relaxed);
        let gain = (event >> 2) as f32 / 65535.;
        let sound = &self.sounds[(event & 3) as usize];
        let left = self.tail.len() - self.cursor;
        self.tail.copy_within(self.cursor.., 0);
        self.tail[left..].fill(0.);
        for (out, sample) in self.tail.iter_mut().zip(sound) {
            *out += sample * gain;
        }
        self.cursor = 0;
    }

    fn take(&mut self, frames: usize) -> &[f32] {
        let start = self.cursor;
        self.cursor = (start + frames).min(self.tail.len());
        &self.tail[start..self.cursor]
    }

    pub(super) fn mix(&mut self, frames: &mut [Frame]) {
        let clicks = self.take(frames.len());
        for ([l, r], click) in frames.iter_mut().zip(clicks) {
            // Keep the image centered. Above half scale, reduce only the
            // feedback, which peaks at 3 * 0.16 even in the worst case.
            let room = 1. - l.abs().max(r.abs());
            let add = click * (room * 2.).min(1.);
            *l += add;
            *r += add;
        }
    }

    pub(super) fn silence<T: SizedSample + FromSample<f32>>(
        &mut self,
        buf: &mut [T],
        channels: usize,
    ) {
        buf.fill(T::from_sample(0.));
        if self.cursor == self.tail.len() {
            return;
        }
        let clicks = self.take(buf.len().div_ceil(channels));
        for (frame, &click) in buf.chunks_mut(channels).zip(clicks) {
            let front = frame.len().min(2);
            frame[..front].fill(T::from_sample(click));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Feedback::*, Monitor, Trigger};
    use crate::audio::{
        Arc, BLOCK, Block, Cursor, Levels, Meter, Project, Relaxed, device_writer, wav,
    };

    #[test]
    fn detents_and_contacts_are_distinct_and_short_at_device_rate() {
        for rate in [8_000, 44_100, 48_000, 96_000] {
            let trigger = Trigger::new(rate);
            let mut monitor = Monitor::new(&trigger);
            let sounds = [Tick, SwitchOn, SwitchOff, Press].map(|sound| {
                trigger.fire(sound, 0.5);
                monitor.begin(&trigger);
                let mut out = vec![1_f32; rate as usize / 40];
                monitor.silence(&mut out, 1);
                assert!(out.iter().all(|s| s.abs() < 0.081));
                assert!(out.iter().any(|s| s.abs() > 0.045));
                assert!(out[rate as usize / 50..].iter().all(|&s| s == 0.));
                out
            });
            for (i, sound) in sounds.iter().enumerate() {
                assert!(!sounds[..i].contains(sound));
            }
        }
    }

    #[test]
    fn repeated_triggers_preserve_tails_and_stereo_headroom() {
        let trigger = Trigger::new(48_000);
        let mut monitor = Monitor::new(&trigger);
        let mut first = [0_f32; 288];
        trigger.fire(SwitchOff, 1.);
        monitor.begin(&trigger);
        monitor.silence(&mut first, 1);
        let expected = monitor.sounds[SwitchOff as usize][first.len()];
        trigger.fire(Tick, 1.);
        monitor.begin(&trigger);
        assert_eq!(monitor.take(1)[0], expected);
        for i in 0..100 {
            trigger.fire(if i % 2 == 0 { SwitchOn } else { SwitchOff }, 2.);
            monitor.begin(&trigger);
            let mut frames = [[0.999, -0.999]; 32];
            monitor.mix(&mut frames);
            assert!(frames.iter().flatten().all(|s| s.abs() <= 1.));
        }
    }

    #[test]
    fn device_feedback_during_playback_and_silence_isolated_from_song() {
        let meter = Arc::new(Meter::default());
        let (mut tx, rx) = rtrb::RingBuffer::new(4);
        let mut write = device_writer(2, rx, meter.clone());
        let mut buf = [1_f32; 96 * 2];
        meter.feedback.fire(Press, 0.);
        write(&mut buf);
        assert_eq!(buf, [0.; 96 * 2]);
        meter.feedback.fire(SwitchOn, 1.);
        write(&mut buf);
        assert!(buf.iter().any(|s| s.abs() > 0.1));
        assert_eq!(meter.played_frames.load(Relaxed), 0);
        assert!(
            tx.push(Block {
                frames: [[0.25; 2]; BLOCK],
                beat: 1.,
                generation: 0,
                epoch: 0,
                levels: Levels {
                    mix: [0.25; 2],
                    ..Default::default()
                },
                finished: true,
            })
            .is_ok()
        );
        let mut out = [0_f32; (BLOCK + 64) * 2];
        write(&mut out);
        assert!(out[..BLOCK * 2].iter().any(|&s| s != 0.25));
        assert!(out[BLOCK * 2..].iter().any(|&s| s != 0.));
        assert!(out.as_chunks::<2>().0.iter().all(|s| s[0] == s[1]));
        assert_eq!(meter.played_frames.load(Relaxed), BLOCK as u32);
        assert_eq!(meter.levels.take().mix, [0.25; 2]);
        assert_eq!(meter.missing.load(Relaxed), 0);

        for (rate, mono) in [(48_000, false), (24_000, true)] {
            let mut bytes = Cursor::new(Vec::new());
            wav(&mut bytes, &Project::default(), rate, 0., 1024, mono).unwrap();
            bytes.set_position(0);
            let mut reader = hound::WavReader::new(bytes).unwrap();
            assert!(reader.samples::<i16>().all(|s| s.unwrap() == 0));
        }
    }
}
