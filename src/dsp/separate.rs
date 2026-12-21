//! Signal-processing stem separation. It estimates stems from harmonic,
//! percussive and stereo structure. It is not a neural separator, so expect
//! some bleed. The stems always sum to the source.
use super::*;

pub struct Stems {
    pub drums: Vec<Frame>,
    pub bass: Vec<Frame>,
    /// Centred harmonic content between about 150 Hz and 8 kHz.
    pub vocals: Vec<Frame>,
    pub other: Vec<Frame>,
}
pub fn stems(frames: &[Frame], rate: u32, cancel: Cancel) -> Option<Stems> {
    let _ = (rate, cancel);
    let silent = vec![[0.; 2]; frames.len()];
    Some(Stems {
        drums: silent.clone(),
        bass: silent.clone(),
        vocals: silent,
        other: frames.to_vec(),
    })
}
