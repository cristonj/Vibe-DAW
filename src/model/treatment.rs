//! Non-destructive time and pitch treatment of an audio clip. `Clip::semitones`
//! stays the varispeed ("tape") control: it changes pitch and length together.
//! Everything here is independent and rendered by `dsp::stretch`.
use super::*;

pub const MAX_WARP_MARKERS: usize = 1024;

/// Pins a position in the recording to a musical position in the clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarpMarker {
    /// Seconds into the recording, as it is read (after `reverse`).
    pub source: f32,
    /// Quarter notes from the clip start. Negative once a clip has been trimmed.
    pub beat: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StretchMode {
    /// Full mixes, chords and sustained sound.
    #[default]
    Music,
    /// A single voice or monophonic line.
    Voice,
    /// Preserve attacks with short frames.
    Drums,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Treatment {
    /// Output seconds per source second at a constant pitch. 2 is half speed.
    pub stretch: f32,
    /// Pitch shift that keeps the length.
    pub pitch: f32,
    /// None lets formants move with pitch. Some(0) keeps them in place.
    pub formant: Option<f32>,
    /// Follow the song tempo from this recorded BPM. Replaces `stretch`.
    pub source_bpm: Option<f32>,
    pub mode: StretchMode,
    /// Two or more markers replace `stretch` and `source_bpm`. Strictly
    /// increasing in both fields. Slopes continue beyond the outer markers.
    pub markers: SharedList<WarpMarker>,
}
impl Default for Treatment {
    fn default() -> Self {
        Self {
            stretch: 1.,
            pitch: 0.,
            formant: None,
            source_bpm: None,
            mode: StretchMode::Music,
            markers: SharedList::default(),
        }
    }
}
impl Treatment {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    /// False when the original recording can be played untouched.
    pub fn active(&self) -> bool {
        self.stretch != 1.
            || self.pitch != 0.
            || self.formant.is_some_and(|f| f != 0.)
            || self.source_bpm.is_some()
            || self.markers.len() >= 2
    }
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            (0.125..=8.).contains(&self.stretch)
                && (-36.0..=36.).contains(&self.pitch)
                && self.formant.is_none_or(|f| (-24.0..=24.).contains(&f))
                && self.source_bpm.is_none_or(|b| (20.0..=400.).contains(&b)),
            "Stretch must be 0.125 to 8, pitch -36 to 36 and formant -24 to 24"
        );
        ensure!(
            self.markers.len() <= MAX_WARP_MARKERS
                && self.markers.len() != 1
                && self
                    .markers
                    .iter()
                    .all(|m| (0.0..=8192.).contains(&m.source)
                        && (-MAX_BEATS..=MAX_BEATS).contains(&m.beat))
                && self
                    .markers
                    .windows(2)
                    .all(|w| w[0].source < w[1].source && w[0].beat < w[1].beat),
            "Warp markers need at least two points in increasing order"
        );
        Ok(())
    }
}

/// A looped region of the recording in source seconds. Used when `repeat` is on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoopRegion {
    pub start: f32,
    pub end: f32,
    /// Seconds of overlap at the loop seam.
    #[serde(default)]
    pub crossfade: f32,
}
impl LoopRegion {
    pub(super) fn valid(&self) -> bool {
        self.start >= 0.
            && self.end >= self.start + 0.001
            && self.end <= 8192.
            && self.crossfade >= 0.
            && self.crossfade <= (self.end - self.start) / 2.
    }
}

/// An alternative recording kept behind a clip. The clip plays its own
/// `sample` and `offset`. Choosing a take swaps them. Split a clip to comp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Take {
    pub name: String,
    pub sample: usize,
    #[serde(default)]
    pub offset: f32,
    /// 1 to 5. Zero is unrated.
    #[serde(default)]
    pub rating: u8,
}
