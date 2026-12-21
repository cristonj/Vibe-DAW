//! Measurements the Producer and the editor rely on.
use super::*;
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Levels {
    pub seconds: f32,
    /// Null when silent.
    pub peak_dbfs: Option<f32>,
    pub true_peak_dbfs: Option<f32>,
    pub rms_dbfs: Option<f32>,
    /// Integrated loudness, ITU-R BS.1770 gating.
    pub lufs: Option<f32>,
    pub crest_db: Option<f32>,
    /// Samples at or above full scale.
    pub clipped: usize,
    /// -1 to 1. Low or negative values collapse in mono.
    pub correlation: Option<f32>,
    /// Side energy relative to mid in dB.
    pub width_db: Option<f32>,
    pub dc_offset: f32,
}
pub fn levels(frames: &[Frame], rate: u32) -> Levels {
    let _ = (frames, rate);
    Levels::default()
}

/// Mean level in dBFS of ten octave bands centred on 31.5 Hz to 16 kHz.
pub const BANDS: [f32; 10] = [
    31.5, 63., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
pub fn spectrum(frames: &[Frame], rate: u32) -> [f32; 10] {
    let _ = (frames, rate);
    [-120.; 10]
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Transient {
    pub second: f32,
    /// 0 to 1 relative to the strongest attack.
    pub strength: f32,
}
/// Attacks in time order. `sensitivity` 0 keeps only the strongest, 1 the most.
pub fn transients(frames: &[Frame], rate: u32, sensitivity: f32) -> Vec<Transient> {
    let _ = (frames, rate, sensitivity);
    vec![]
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Tempo {
    pub bpm: f32,
    /// 0 to 1. Below 0.3 the pulse is unclear.
    pub confidence: f32,
    /// Detected beats in seconds.
    pub beats: Vec<f32>,
}
/// `hint` favours the octave nearest a known tempo.
pub fn tempo(frames: &[Frame], rate: u32, hint: Option<f32>) -> Option<Tempo> {
    let _ = (frames, rate, hint);
    None
}

/// Estimated key such as "F minor" with 0 to 1 confidence.
pub fn key(frames: &[Frame], rate: u32) -> Option<(String, f32)> {
    let _ = (frames, rate);
    None
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Pitch {
    pub second: f32,
    /// Fractional MIDI pitch. None when unvoiced.
    pub midi: Option<f32>,
    pub confidence: f32,
}
/// Monophonic pitch every 10 ms.
pub fn pitch(frames: &[Frame], rate: u32) -> Vec<Pitch> {
    let _ = (frames, rate);
    vec![]
}

/// Stretches quieter than `threshold_db` for at least `min_seconds`, as
/// (start, end) seconds.
pub fn silences(
    frames: &[Frame],
    rate: u32,
    threshold_db: f32,
    min_seconds: f32,
) -> Vec<(f32, f32)> {
    let _ = (frames, rate, threshold_db, min_seconds);
    vec![]
}

/// Warp map aligning `take` to `guide`: (take second, guide second) pairs,
/// strictly increasing in both, from the shapes of their attacks and energy.
pub fn align(take: &[Frame], guide: &[Frame], rate: u32, cancel: Cancel) -> Vec<(f32, f32)> {
    let _ = (take, guide, rate, cancel);
    vec![]
}
