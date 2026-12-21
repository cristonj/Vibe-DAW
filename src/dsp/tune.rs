//! Pitch correction for a single voice or monophonic line.
use super::*;

#[derive(Clone, Debug)]
pub struct Tuning {
    /// Allowed pitch classes, C = 0. All twelve for chromatic.
    pub classes: [bool; 12],
    /// 0 leaves the pitch alone, 1 lands on the target.
    pub strength: f32,
    /// Milliseconds to glide onto each note. 0 is the hard-tuned effect.
    pub glide_ms: f32,
    /// 0 flattens vibrato, 1 keeps it.
    pub vibrato: f32,
    /// Formant shift in semitones. Formants never follow the correction.
    pub formant: f32,
    /// Overrides `classes`: (start second, end second, fractional MIDI pitch).
    pub notes: Vec<(f32, f32, f32)>,
}
impl Default for Tuning {
    fn default() -> Self {
        Self {
            classes: [true; 12],
            strength: 1.,
            glide_ms: 40.,
            vibrato: 1.,
            formant: 0.,
            notes: vec![],
        }
    }
}
pub fn tune(frames: &[Frame], rate: u32, tuning: &Tuning, cancel: Cancel) -> Option<Vec<Frame>> {
    let _ = (rate, tuning, cancel);
    Some(frames.to_vec())
}
