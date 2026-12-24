//! Pitch correction for a single voice or monophonic line.
use super::*;

#[derive(Clone, Debug, PartialEq)]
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
    let pitches = analysis::track(frames, rate, cancel)?;
    let mut last = None::<f32>;
    let mut shift = 0.;
    let mut ratios = Vec::new();
    for (i, p) in pitches.iter().enumerate() {
        let Some(m) = p.midi else {
            ratios.push(1.);
            last = None;
            shift = 0.;
            continue;
        };
        let mut avg = 0.;
        let mut count = 0.;
        for q in &pitches[i.saturating_sub(8)..(i + 9).min(pitches.len())] {
            if let Some(n) = q.midi.filter(|n| (n - m).abs() < 0.85) {
                avg += n;
                count += 1.;
            }
        }
        avg /= count;
        let explicit = tuning
            .notes
            .iter()
            .find(|&&(a, b, _)| p.second >= a && p.second < b)
            .map(|n| n.2);
        let target = explicit.unwrap_or_else(|| {
            let nearest = (-24i32..=150)
                .filter(|n| tuning.classes[n.rem_euclid(12) as usize])
                .map(|n| n as f32)
                .min_by(|a, b| (a - avg).abs().total_cmp(&(b - avg).abs()))
                .unwrap_or(avg);
            last.filter(|v| (v - avg).abs() < (nearest - avg).abs() + 0.18)
                .unwrap_or(nearest)
        });
        last = Some(target);
        let correction = (target - m + tuning.vibrato * (m - avg)) * tuning.strength;
        shift += (correction - shift) * (1. - (-10. / tuning.glide_ms.max(0.01)).exp());
        ratios.push(2f64.powf(shift as f64 / 12.));
    }
    if ratios.is_empty() {
        return Some(frames.to_vec());
    }
    let mut out = stretch::process(
        frames,
        rate,
        &[],
        frames.len(),
        &ratios,
        Some(tuning.formant),
        crate::model::StretchMode::Voice,
        cancel,
    )?;
    // Breaths and consonants stay untouched. Fade over 8 ms at each boundary,
    // because the corrected voice rarely meets the original in phase.
    let step = 1. / (rate as f32 * 0.008).max(1.);
    let voiced = |i: usize| {
        pitches[(i * 100 / rate as usize).min(pitches.len() - 1)]
            .midi
            .is_some()
    };
    let mut wet = if voiced(0) { 1f32 } else { 0. };
    for (i, v) in out.iter_mut().enumerate() {
        wet = (wet + if voiced(i) { step } else { -step }).clamp(0., 1.);
        for c in 0..2 {
            v[c] = frames[i][c] + (v[c] - frames[i][c]) * wet;
        }
    }
    Some(out)
}
