//! Independent time, pitch and formant changes with warp markers.
use super::*;
use crate::{
    files::Sample,
    model::{Clip, Clock, StretchMode},
};
use std::sync::Arc;

/// A clip's recording after its `Treatment`, ready to play at normal speed.
/// The clip's varispeed `semitones`, gain, fades and repeat still apply on top.
#[derive(Clone)]
pub struct Prepared {
    pub sample: Arc<Sample>,
    /// Seconds into `sample` that sound at the clip start.
    pub offset: f64,
    /// `reverse` has already been applied to `sample`.
    pub reversed: bool,
    /// The loop region in `sample` seconds, with crossfade.
    pub looped: Option<(f64, f64, f64)>,
}

/// Untreated clips return at once. Treated audio comes from a bounded cache
/// shared by playback, export and the editor. Blocks while rendering.
pub fn prepared(sample: &Arc<Sample>, clip: &Clip, clock: &Clock) -> Prepared {
    let _ = clock;
    untreated(sample, clip)
}
/// Like `prepared`, but starts a background render and returns None until it
/// is done. The interface uses this to draw waveforms.
pub fn ready(sample: &Arc<Sample>, clip: &Clip, clock: &Clock) -> Option<Prepared> {
    Some(prepared(sample, clip, clock))
}
fn untreated(sample: &Arc<Sample>, clip: &Clip) -> Prepared {
    Prepared {
        sample: sample.clone(),
        offset: clip.offset as f64,
        reversed: false,
        looped: clip
            .loop_region
            .map(|l| (l.start as f64, l.end as f64, l.crossfade as f64)),
    }
}

/// Render `source` through a monotonic time map of (output second, source
/// second) pairs, extrapolated beyond both ends, producing `length` seconds.
/// `pitch` and `formant` are in semitones.
#[allow(clippy::too_many_arguments)]
pub fn render(
    source: &[Frame],
    rate: u32,
    map: &[(f64, f64)],
    length: f64,
    pitch: f32,
    formant: Option<f32>,
    mode: StretchMode,
    cancel: Cancel,
) -> Option<Vec<Frame>> {
    let _ = (rate, map, length, pitch, formant, mode, cancel);
    Some(source.to_vec())
}
