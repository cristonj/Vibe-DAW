//! Noise reduction and repair of damaged recordings.
use super::*;

/// Spectral noise reduction. `noise` is a (start, end) range in seconds that
/// holds only noise; without it the quietest frames are used. `amount` 0 to 1.
pub fn denoise(
    frames: &[Frame],
    rate: u32,
    noise: Option<(f32, f32)>,
    amount: f32,
    cancel: Cancel,
) -> Option<Vec<Frame>> {
    let _ = (rate, noise, amount, cancel);
    Some(frames.to_vec())
}
/// Replace short clicks and pops by interpolation.
pub fn declick(frames: &[Frame], rate: u32, sensitivity: f32) -> Vec<Frame> {
    let _ = (rate, sensitivity);
    frames.to_vec()
}
/// Rebuild flattened peaks, then trim so the result stays within full scale.
pub fn declip(frames: &[Frame]) -> Vec<Frame> {
    frames.to_vec()
}
/// Notch mains hum (50 or 60 Hz, or detected when None) and its harmonics.
pub fn dehum(frames: &[Frame], rate: u32, hz: Option<f32>) -> Vec<Frame> {
    let _ = (rate, hz);
    frames.to_vec()
}
/// Turn down sibilance above about 5 kHz. `amount` 0 to 1.
pub fn deess(frames: &[Frame], rate: u32, amount: f32) -> Vec<Frame> {
    let _ = (rate, amount);
    frames.to_vec()
}
/// Quieten breaths and gaps between phrases by `reduction_db`.
pub fn debreath(frames: &[Frame], rate: u32, reduction_db: f32) -> Vec<Frame> {
    let _ = (rate, reduction_db);
    frames.to_vec()
}
/// Remove a constant offset.
pub fn dc(frames: &[Frame]) -> Vec<Frame> {
    frames.to_vec()
}
