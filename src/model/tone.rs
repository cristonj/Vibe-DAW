//! How a built-in instrument is played: its envelope, brightness and detune.
use super::*;

/// Changes to a built-in voice. A track without one plays the voice as it is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tone {
    /// Seconds to full level.
    pub attack: f32,
    /// Seconds for a held note to fall to a tenth.
    pub decay: f32,
    /// Seconds the note takes to fade after it ends.
    pub release: f32,
    /// How strong the overtones are, from 0 to 1.
    pub brightness: f32,
    /// How far two copies of the note are apart, in cents.
    pub detune: f32,
}
type Preset = (&'static str, [f32; 5]);

impl Tone {
    pub const TIME: f32 = 10.;
    pub const FALL: f32 = 60.;
    pub const DETUNE: f32 = 50.;
    fn new([attack, decay, release, brightness, detune]: [f32; 5]) -> Self {
        Self {
            attack,
            decay,
            release,
            brightness,
            detune,
        }
    }
    /// The values that sound like the voice without any changes. Drums have none.
    pub fn of(sound: Sound) -> Option<Self> {
        let tenth = std::f32::consts::LN_10;
        Some(Self::new(match sound {
            Sound::Keys => [0.008, tenth / 1.4, 0.028, 0.5, 0.],
            Sound::Bass => [0.005, tenth / 0.42, 0.028, 0.5, 0.],
            Sound::Lead => [0.018, tenth / 0.48, 0.028, 0.5, 0.],
            Sound::Bell => [0.003, tenth / 2.4, 0.028, 0.5, 0.],
            Sound::Pad => [0.25, tenth / 0.16, 0.24, 0., 0.],
            Sound::Pluck => [0.002, tenth / 3.6, 0.028, 0.5, 0.],
            Sound::Drums | Sound::Audio => return None,
        }))
    }
    /// Starting points for a voice, by name.
    pub fn presets(sound: Sound) -> impl Iterator<Item = (&'static str, Self)> {
        let list: &[Preset] = match sound {
            Sound::Keys => &[
                ("Soft keys", [0.03, 2.2, 0.35, 0.28, 0.]),
                ("Bright tine", [0.003, 1.1, 0.12, 0.85, 0.]),
                ("Chorus keys", [0.01, 2.4, 0.3, 0.5, 9.]),
                ("Long sustain", [0.008, 8., 1.2, 0.42, 3.]),
            ],
            Sound::Bass => &[
                ("Round bass", [0.012, 6., 0.08, 0.2, 0.]),
                ("Growl", [0.004, 4., 0.05, 1., 6.]),
                ("Short bass", [0.002, 0.45, 0.05, 0.6, 0.]),
                ("Long sub", [0.02, 20., 0.5, 0., 0.]),
            ],
            Sound::Lead => &[
                ("Soft lead", [0.05, 8., 0.2, 0.25, 0.]),
                ("Sharp lead", [0.004, 3., 0.04, 0.9, 0.]),
                ("Twin lead", [0.015, 6., 0.12, 0.55, 12.]),
                ("Slow swell", [0.6, 15., 0.8, 0.4, 8.]),
            ],
            Sound::Bell => &[
                ("Music box", [0.002, 0.5, 0.2, 0.35, 0.]),
                ("Long chime", [0.003, 3.5, 2.5, 0.5, 2.]),
                ("Metal bar", [0.002, 1.2, 0.6, 1., 4.]),
                ("Soft mallet", [0.004, 0.3, 0.1, 0.2, 0.]),
            ],
            Sound::Pad => &[
                ("Warm bed", [0.6, 20., 1.5, 0., 5.]),
                ("Bright pad", [0.4, 20., 2., 0.7, 4.]),
                ("Slow pad", [2., 30., 3.5, 0.3, 8.]),
                ("Quick pad", [0.05, 8., 0.3, 0.2, 0.]),
            ],
            Sound::Pluck => &[
                ("Nylon", [0.004, 0.9, 0.15, 0.3, 0.]),
                ("Bright string", [0.001, 0.7, 0.1, 0.9, 0.]),
                ("Muted string", [0.003, 0.2, 0.04, 0.2, 0.]),
                ("Twelve string", [0.002, 1.4, 0.4, 0.65, 10.]),
            ],
            Sound::Drums | Sound::Audio => &[],
        };
        list.iter().map(|(name, v)| (*name, Self::new(*v)))
    }
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            (0.0..=Self::TIME).contains(&self.attack)
                && (0.01..=Self::FALL).contains(&self.decay)
                && (0.0..=Self::TIME).contains(&self.release)
                && (0.0..=1.).contains(&self.brightness)
                && (0.0..=Self::DETUNE).contains(&self.detune),
            "Invalid instrument sound"
        );
        Ok(())
    }
}

#[test]
fn every_preset_is_valid_and_differs_from_the_plain_voice() {
    for sound in Sound::SYNTHS {
        let Some(plain) = Tone::of(sound) else {
            assert_eq!(Tone::presets(sound).count(), 0);
            continue;
        };
        plain.validate().unwrap();
        assert_eq!(Tone::presets(sound).count(), 4);
        for (name, tone) in Tone::presets(sound) {
            tone.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_ne!(tone, plain, "{name}");
        }
    }
}
