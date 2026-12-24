//! A built-in voice with the musician's own envelope, brightness and detune.
//! Everything that takes time to work out is done before the note plays.
use super::*;
use crate::model::Tone;

#[derive(Clone, Copy)]
pub(super) struct Timbre {
    sound: Sound,
    attack: f32,
    /// The exponent of a held note's fall, per second.
    fall: f32,
    release: f32,
    /// How deep the overtones that move with the note go.
    depth: f32,
    /// Overtone levels, and the level that keeps them as loud as before.
    partials: [f32; 6],
    level: f32,
    /// The two copies' frequencies beside the note's.
    apart: Option<[f64; 2]>,
}
/// The plain voices' overtone levels.
const LEAD: [f32; 6] = [1., 1. / 2., 1. / 3., 1. / 4., 1. / 5., 1. / 6.];
const BASS: [f32; 3] = [1.35, 0.27, 0.12];
const PLUCK: [f32; 3] = [1., 0.5, 0.26];

impl Timbre {
    pub fn new(sound: Sound, tone: &Tone, hz: f32, rate: u32) -> Self {
        // Nothing at 0, the plain voice at a half, and two and a half times that at 1.
        let b = tone.brightness;
        let depth = if b <= 0.5 {
            b * 2.
        } else {
            1. + (b - 0.5) * 3.
        };
        // Overtones past the highest frequency there is would fold back down.
        let room = |i: usize| f32::from(hz * i as f32 * 2. < rate as f32);
        let mut partials = [0.; 6];
        let plain: &[f32] = match sound {
            Sound::Lead => &LEAD,
            Sound::Bass => &BASS,
            Sound::Pluck => &PLUCK,
            Sound::Pad => &[1.],
            _ => &[],
        };
        for (i, level) in plain.iter().enumerate() {
            partials[i] = match (sound, i) {
                (_, 0) => *level,
                // A saw's overtones fall slower the brighter it is.
                (Sound::Lead, _) if depth > 0. => ((i + 1) as f32).powf(-1. / depth),
                (Sound::Lead, _) => 0.,
                _ => level * depth,
            } * room(i + 1);
        }
        if sound == Sound::Pad {
            (partials[1], partials[2]) = (b * 0.5 * room(2), b * 0.3 * room(3));
        }
        let power = |p: &[f32]| p.iter().map(|x| x * x).sum::<f32>().sqrt();
        let loud = power(&partials);
        let level = if plain.is_empty() || loud == 0. {
            1.
        } else {
            power(plain) / loud
        };
        let half = f64::from(tone.detune) / 2400.;
        Self {
            sound,
            attack: tone.attack.max(0.0005),
            fall: std::f32::consts::LN_10 / tone.decay,
            release: tone.release.max(0.001),
            depth,
            partials,
            level,
            apart: (tone.detune > 0.).then(|| [2f64.powf(-half), 2f64.powf(half)]),
        }
    }
    /// Frames a note sounds past its written end. The plain voice fades within it.
    pub fn after(sound: Sound, tone: &Tone, rate: u32) -> u64 {
        let plain = Tone::of(sound).map_or(0., |t| t.release);
        ((tone.release - plain).max(0.) * rate as f32) as u64
    }
    /// `cycles` is how many turns of the wave there were since the note began.
    pub fn sound(&self, cycles: f64, t: f32, remaining: f32) -> f32 {
        let wave = |cycles: f64| self.wave(cycles.fract() as f32 * TAU, t);
        let signal = match self.apart {
            None => wave(cycles),
            // Two copies that drift apart are quieter than two that agree.
            Some([a, b]) => 0.62 * (wave(cycles * a) + wave(cycles * b)),
        };
        signal
            * 0.42
            * (-self.fall * t).exp()
            * (t / self.attack).min(1.)
            * (remaining / self.release).min(1.)
    }
    fn wave(&self, x: f32, t: f32) -> f32 {
        let d = self.depth;
        let sum = |n: usize| {
            (0..n)
                .map(|i| (x * (i + 1) as f32).sin() * self.partials[i])
                .sum::<f32>()
        };
        self.level
            * match self.sound {
                Sound::Keys => {
                    (x + 1.24 * d * (2. * x).sin() * (-4. * t).exp()).sin()
                        + 0.22 * d * (x * 2.004).sin()
                }
                Sound::Bell => (x + 1.4 * d * (x * 2.71).sin() * (-3.1 * t).exp()).sin(),
                Sound::Pad => {
                    0.52 * (self.partials[0] * (x.sin() + (x * 1.004).sin() + (x * 0.997).sin())
                        + 3. * (sum(3) - self.partials[0] * x.sin()))
                }
                Sound::Pluck => {
                    1.2 * (self.partials[0] * x.sin()
                        + self.partials[1] * (x * 2.01).sin()
                        + self.partials[2] * (x * 3.).sin())
                }
                Sound::Bass => sum(3),
                Sound::Lead => sum(6),
                Sound::Drums | Sound::Audio => 0.,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(sound: Sound, tone: Option<Tone>, length: f32) -> Project {
        let mut p = Project {
            bpm: 120.,
            swing: 0.,
            ..Default::default()
        };
        let mut t = Track::new("Voice", sound);
        t.tone = tone;
        let mut c = Clip::new("Notes", 0., 4.);
        c.add(57, 0., length, 0.8);
        c.add(64, 0.5, length, 0.6);
        t.clips.push(c);
        p.tracks = vec![t];
        p
    }
    fn heard(p: &Project) -> Vec<Frame> {
        let events = Channel::score(&p.tracks[0], p, 48_000, p.clock(), None);
        let active: Vec<_> = (0..events.len())
            .map(|event| Voice { event, offset: 0 })
            .collect();
        (0..96_000)
            .map(|f| {
                let on: Vec<_> = active
                    .iter()
                    .copied()
                    .filter(|v| events[v.event].start <= f)
                    .collect();
                Channel::voices(&events, &on, f, 48_000., p.tracks[0].sound)
            })
            .collect()
    }
    fn loudest(frames: &[Frame]) -> f32 {
        frames.iter().map(|f| f[0].abs()).fold(0., f32::max)
    }

    #[test]
    fn a_track_without_a_tone_keeps_the_plain_voice_and_a_plain_tone_matches_it() {
        for sound in Sound::SYNTHS {
            let before = song(sound, None, 0.5);
            let events = Channel::score(&before.tracks[0], &before, 48_000, before.clock(), None);
            assert!(events.iter().all(|e| e.performance.is_none()), "{sound:?}");
            let plain = Tone::of(sound);
            let after = song(sound, plain, 0.5);
            let (a, b) = (heard(&before), heard(&after));
            let off = a
                .iter()
                .zip(&b)
                .map(|(a, b)| (a[0] - b[0]).powi(2))
                .sum::<f32>()
                .sqrt()
                / (a.len() as f32).sqrt();
            assert!(off < 0.0005, "{sound:?} differs by {off}");
        }
    }
    #[test]
    fn a_long_release_sounds_past_the_note_in_playback_and_in_a_file() {
        let mut tone = Tone::of(Sound::Keys).unwrap();
        tone.decay = 20.;
        let short = heard(&song(Sound::Keys, Some(tone), 0.5));
        tone.release = 1.;
        let long = heard(&song(Sound::Keys, Some(tone), 0.5));
        // The last note ends after one beat, which is half a second.
        let after = 26_000..40_000;
        assert_eq!(loudest(&short[after.clone()]), 0.);
        assert!(loudest(&long[after]) > 0.05);
        assert!(loudest(&long[90_000..]) == 0., "it ends");
        let mut p = song(Sound::Keys, Some(tone), 0.5);
        // The clip ends with its last note, so only the release is left.
        p.tracks[0].clips[0].length = 1.;
        let file = render_track(&p, 0, &|| false).unwrap();
        assert!(file.len() > 24_000 + 40_000, "{}", file.len());
        assert!(loudest(&file[30_000..40_000]) > 0.01);
    }
    #[test]
    fn each_control_changes_the_sound_and_every_preset_stays_in_range() {
        for sound in Sound::SYNTHS {
            let Some(plain) = Tone::of(sound) else {
                continue;
            };
            let level = loudest(&heard(&song(sound, None, 2.)));
            for (name, tone) in Tone::presets(sound) {
                let frames = heard(&song(sound, Some(tone), 2.));
                let top = loudest(&frames);
                assert!(top.is_finite() && top > 0.02, "{name} {top}");
                assert!(top < level * 1.8, "{name} {top} beside {level}");
            }
            let base = heard(&song(sound, Some(plain), 2.));
            for change in [
                |t: &mut Tone| t.attack = 0.4,
                |t: &mut Tone| t.decay = 0.2,
                |t: &mut Tone| t.release = 0.8,
                |t: &mut Tone| t.brightness = 0.9,
                |t: &mut Tone| t.detune = 15.,
            ] {
                let mut tone = plain;
                change(&mut tone);
                assert!(heard(&song(sound, Some(tone), 2.)) != base, "{sound:?}");
            }
        }
    }
}
