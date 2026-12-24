//! Sampled instruments, performance controls and frozen tracks.
use super::*;

pub const MAX_ZONES: usize = 256;
pub const MAX_CONTROL_POINTS: usize = 16_384;

/// One recording mapped over a key and velocity range. Overlapping zones layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub sample: usize,
    /// The file the recording came from. Empty when it came from the song.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The MIDI pitch that plays the recording at its original speed.
    pub root: u8,
    pub low: u8,
    pub high: u8,
    #[serde(default)]
    pub velocity_low: f32,
    #[serde(default = "one")]
    pub velocity_high: f32,
    /// Slice bounds in source seconds. A zero end plays to the end.
    #[serde(default)]
    pub start: f32,
    #[serde(default)]
    pub end: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub tune: f32,
    #[serde(default)]
    pub looped: Option<LoopRegion>,
}
fn one() -> f32 {
    1.
}

/// Replaces a MIDI track's built-in voice. `Track::sound` stays a MIDI sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sampler {
    pub name: String,
    pub zones: Vec<Zone>,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// Play each slice to its end, ignoring note length.
    pub one_shot: bool,
}
impl Default for Sampler {
    fn default() -> Self {
        Self {
            name: "Sampler".into(),
            zones: vec![],
            attack: 0.002,
            decay: 0.1,
            sustain: 1.,
            release: 0.08,
            one_shot: false,
        }
    }
}
impl Sampler {
    pub(super) fn validate(&self, samples: usize) -> Result<()> {
        ensure!(
            self.zones.len() <= MAX_ZONES && self.name.len() <= 256,
            "An instrument holds up to 256 zones"
        );
        ensure!(
            [self.attack, self.decay, self.release]
                .iter()
                .all(|t| (0.0..=30.).contains(t))
                && (0.0..=1.).contains(&self.sustain),
            "Invalid instrument envelope"
        );
        for z in &self.zones {
            ensure!(
                z.sample < samples
                    && z.name.len() <= 256
                    && z.root < 128
                    && z.low <= z.high
                    && z.high < 128
                    && (0.0..=1.).contains(&z.velocity_low)
                    && (z.velocity_low..=1.).contains(&z.velocity_high)
                    && (0.0..=8192.).contains(&z.start)
                    && (z.end == 0. || (z.end > z.start && z.end <= 8192.))
                    && (-60.0..=24.).contains(&z.gain_db)
                    && (-1.0..=1.).contains(&z.pan)
                    && (-48.0..=48.).contains(&z.tune)
                    && z.looped.is_none_or(|l| l.valid()),
                "Invalid instrument zone"
            );
        }
        Ok(())
    }
}

/// Continuous MIDI performance data, stored on the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// Semitones, -48 to 48.
    PitchBend,
    /// CC 1. Vibrato on built-in voices. Every control below is 0 to 1.
    Modulation,
    /// CC 11.
    Expression,
    /// CC 64. Notes ring while this is 0.5 or higher.
    Sustain,
    /// Channel aftertouch.
    Pressure,
    Cc(u8),
}
impl Control {
    pub fn range(self) -> std::ops::RangeInclusive<f32> {
        if self == Self::PitchBend {
            -48.0..=48.
        } else {
            0.0..=1.
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlPoint {
    pub control: Control,
    /// Quarter notes from the clip start. Holds until the next point.
    pub beat: f32,
    pub value: f32,
    /// Glide to the next point of the same control.
    #[serde(default)]
    pub glide: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Articulation {
    #[default]
    Normal,
    Staccato,
    Legato,
    Accent,
    Mute,
    Slide,
    Trill,
    Tremolo,
    Pizzicato,
}

/// Per-note expression, exported as MPE.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Expression {
    /// Semitones from the written pitch at the attack and at the release.
    pub bend_from: f32,
    pub bend_to: f32,
    pub pressure: f32,
    pub timbre: f32,
    pub pan: f32,
    pub articulation: Articulation,
    /// How much of a slide's length its pitch takes to arrive, from 0 to 1.
    #[serde(skip_serializing_if = "whole")]
    pub glide: f32,
}
fn whole(v: &f32) -> bool {
    *v == 1.
}
impl Default for Expression {
    fn default() -> Self {
        Self {
            bend_from: 0.,
            bend_to: 0.,
            pressure: 0.,
            timbre: 0.5,
            pan: 0.,
            articulation: Articulation::Normal,
            glide: 1.,
        }
    }
}
impl Expression {
    /// Semitones left of a slide that started `interval` away, partway through a note.
    pub fn slide(&self, interval: f32, progress: f32) -> f32 {
        interval * (1. - progress / self.glide.max(0.001)).max(0.)
    }
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self) -> bool {
        [self.bend_from, self.bend_to]
            .iter()
            .all(|b| (-48.0..=48.).contains(b))
            && (0.0..=1.).contains(&self.pressure)
            && (0.0..=1.).contains(&self.timbre)
            && (0.0..=1.).contains(&self.glide)
            && (-1.0..=1.).contains(&self.pan)
    }
}

/// Holds a silent key during notes with this articulation, for sampled
/// libraries in a VST3 instrument.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keyswitch {
    pub articulation: Articulation,
    pub pitch: u8,
}

/// One audible span inside a frozen track print, positioned in exact 48 kHz frames
/// from beat 0 so stretches of digital silence do not have to be stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrozenSpan {
    pub start: u64,
    pub sample: usize,
}

/// The rendered sound of a track, played from beat 0 in place of its clips,
/// instrument, inserts and channel effects. Fader, pan, mute, solo, sends and
/// output still apply. The original material stays and returns on unfreeze.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frozen {
    pub sample: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<FrozenSpan>,
}
impl Frozen {
    pub fn single(sample: usize) -> Self {
        Self {
            sample,
            spans: Vec::new(),
        }
    }
}

/// Timing and accent feel taken from a performance, on a repeating grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Groove {
    pub name: String,
    /// Quarter notes per step.
    pub grid: f32,
    /// Per step: lateness in quarter notes, and velocity scale.
    pub steps: Vec<(f32, f32)>,
}
impl Groove {
    pub(super) fn valid(&self) -> bool {
        self.name.len() <= 256
            && (0.03125..=4.).contains(&self.grid)
            && (1..=256).contains(&self.steps.len())
            && self
                .steps
                .iter()
                .all(|s| (-1.0..=1.).contains(&s.0) && (0.0..=4.).contains(&s.1))
    }
}
