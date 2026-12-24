//! Measures how long a sound takes from Vibe to the ears and back in. Clicks are
//! played and recorded, and what the recording shows is the delay the devices do
//! not report themselves.
use super::*;
use crate::panel::Delay;

const RATE: u32 = 48_000;
/// When the clicks sound, in seconds. Uneven, so none is taken for another.
const CLICKS: [f32; 4] = [0.5, 0.9, 1.45, 1.75];
const LENGTH: f32 = 2.4;
/// How far off a click is looked for, in seconds.
const EARLY: f32 = 0.1;
const LATE: f32 = 0.45;

#[derive(Default)]
pub(crate) struct Probe {
    live: Option<Capture>,
    pub said: Option<String>,
}
impl Probe {
    pub(crate) fn busy(&self) -> bool {
        self.live.is_some()
    }
}

/// A short burst that stands out of noise, falling from 6 to 1 kHz.
fn burst(rate: u32) -> Vec<f32> {
    let n = (rate as f32 * 0.012) as usize;
    let mut phase = 0.;
    (0..n)
        .map(|i| {
            let t = i as f32 / n as f32;
            phase += (6000. - 5000. * t) / rate as f32;
            (phase * std::f32::consts::TAU).sin() * (std::f32::consts::PI * t).sin() * 0.7
        })
        .collect()
}
fn clicks() -> Result<Project> {
    let mut mono = vec![0.; (LENGTH * RATE as f32) as usize];
    for at in CLICKS {
        let from = (at * RATE as f32) as usize;
        for (o, v) in mono[from..].iter_mut().zip(burst(RATE)) {
            *o = v;
        }
    }
    let mut bytes = Vec::new();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::new(std::io::Cursor::new(&mut bytes), spec)?;
    for v in &mono {
        wav.write_sample((v * 8_388_607.) as i32)?;
    }
    wav.finalize()?;
    let sample = files::Sample::decode(bytes, mono.len())?;
    let mut p = Project {
        bpm: 60.,
        ..Default::default()
    };
    let mut track = Track::new("Clicks", Sound::Audio);
    let mut clip = Clip::new("Clicks", 0., LENGTH);
    clip.sample = Some(0);
    track.clips.push(clip);
    p.tracks.push(track);
    p.samples.push(sample);
    Ok(p)
}
/// How late the clicks are in `heard`, in seconds. Nothing when they do not
/// stand out, because a wrong number would move every take.
fn lateness(heard: &[[f32; 2]], rate: u32) -> Option<f32> {
    let shape = burst(rate);
    let at = |seconds: f32| (seconds * rate as f32) as isize;
    let match_at = |from: isize| -> f32 {
        let mut sum = 0.;
        for (i, s) in shape.iter().enumerate() {
            let frame = usize::try_from(from + i as isize).ok();
            sum += frame.and_then(|i| heard.get(i)).map_or(0., |f| f[0]) * s;
        }
        sum.abs()
    };
    // Every click has to agree, so one loud noise cannot win.
    let scores: Vec<f32> = (at(-EARLY)..at(LATE))
        .map(|late| {
            CLICKS
                .iter()
                .map(|c| match_at(at(*c) + late))
                .fold(f32::INFINITY, f32::min)
        })
        .collect();
    let (best, top) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    let usual = scores.iter().sum::<f32>() / scores.len() as f32;
    (*top > 1e-3 && *top > usual * 12.).then(|| (best as isize + at(-EARLY)) as f32 / rate as f32)
}

impl Studio {
    pub(in crate::studio) fn delay_probe(&self) -> &Probe {
        &self.recording.probe
    }
    /// Plays the clicks and listens for them.
    pub(in crate::studio) fn measure_delay(&mut self) {
        if self.recording.open || self.recording.probe.busy() || cfg!(test) {
            return;
        }
        self.playing = false;
        self.sync();
        self.recording.probe.said = None;
        if let Err(e) = self.start_probe() {
            self.recording.probe.said = Some(format!("{e:#}"));
        }
    }
    fn start_probe(&mut self) -> Result<()> {
        let wanted = self.producer.devices().input.clone();
        let mut inputs = input::inputs()?;
        let i = inputs
            .iter()
            .position(|d| Some(&d.name) == wanted.as_ref())
            .unwrap_or(0);
        let input = inputs.swap_remove(i);
        let rate = input.config.sample_rate().0;
        self.open_player();
        if let Some(e) = self.error.take() {
            anyhow::bail!(e);
        }
        let player = self.player.as_ref();
        let playback = player.map(audio::Player::next_playback);
        let route = self.producer.studio_prefs().record.routes[..]
            .first()
            .copied()
            .filter(|r| r.first + r.channels() <= input.config.channels() as usize)
            .unwrap_or_default();
        let limit = (LENGTH * rate as f32) as usize;
        let live = Capture::start(input, vec![route], limit, false, playback, 0., None)?;
        self.recording.probe.live = Some(live);
        Ok(())
    }
    pub(in crate::studio) fn poll_delay(&mut self, ctx: &Context) {
        let Some(c) = &mut self.recording.probe.live else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(16));
        if c.ready() && !c.playing {
            c.playing = true;
            if let (Some(player), Ok(song)) = (&self.player, clicks()) {
                player.click(0., 0.);
                player.start_song(song, 0., true, Some(LENGTH + 1.));
            }
        }
        let Ok(result) = c.result.try_recv() else {
            return;
        };
        let (rate, lag) = (c.rate, c.lag());
        self.recording.probe.live = None;
        let out = self.player.as_ref().map_or(0., audio::Player::lag);
        self.sync();
        self.recording.probe.said = Some(match result {
            Ok(Some(take)) => match lateness(&take.samples[0].frames, rate) {
                Some(late) => {
                    let delay = Delay {
                        total: (late + (lag + out) as f32) * 1000.,
                        hidden: late * 1000.,
                    };
                    let mut devices = self.producer.devices().clone();
                    devices.delay = Some(delay);
                    self.producer.set_devices(devices);
                    "Measured. New takes line up with the song.".into()
                }
                None => "Couldn’t hear the clicks. Turn the speakers up near the microphone, or \
                         connect an output to the input with a cable."
                    .into(),
            },
            Ok(None) => "Nothing was recorded.".into(),
            Err(e) => format!("{e:#}"),
        });
    }
}

#[test]
fn clicks_are_found_in_noise_and_silence_is_never_measured() -> Result<()> {
    let song = clicks()?;
    let clean = &song.samples[0].frames;
    let mut seed = 7_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 8_388_608. - 1.
    };
    let hush: Vec<_> = (0..clean.len()).map(|_| [noise() * 0.02; 2]).collect();
    assert_eq!(lateness(&hush, RATE), None);
    assert_eq!(lateness(&vec![[0.; 2]; clean.len()], RATE), None);
    for late in [-0.02_f32, 0., 0.0137, 0.18] {
        let by = (late * RATE as f32).round() as isize;
        // Quiet, upside down and in a noisy room.
        let heard: Vec<_> = (0..clean.len() as isize)
            .map(|i| {
                let from = usize::try_from(i - by).ok();
                let v = from.and_then(|i| clean.get(i)).map_or(0., |f| f[0]);
                [v * -0.1 + hush[i as usize][0]; 2]
            })
            .collect();
        let found = lateness(&heard, RATE).expect("clicks");
        assert!((found - late).abs() < 0.0002, "{late}: {found}");
    }
    Ok(())
}
