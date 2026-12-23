//! Cut stretches of true digital silence out of printed audio (bounce, freeze,
//! stems and Producer prints) while keeping playback sample-identical.
use super::*;
use crate::files::{self, Sample};

/// Half an LSB of signed 24-bit PCM. Any frame strictly below this on both
/// channels quantizes to exact integer zero when stored at 24-bit.
const DIGITAL_ZERO: f32 = 0.5 / 8_388_607.0;

#[inline]
fn audible(frame: [f32; 2]) -> bool {
    frame[0].abs() >= DIGITAL_ZERO || frame[1].abs() >= DIGITAL_ZERO
}

/// Minimum stretch of digital silence worth splitting: about one bar, never
/// shorter than half a second so fast meters do not fragment.
pub(crate) fn bar_frames(p: &Project, rate: u32) -> usize {
    let bar = p.clock().span(0., f64::from(p.meter.bar_end(1)));
    ((bar * f64::from(rate)).round() as usize).max(rate as usize / 2)
}

/// Finds audible frame ranges after dropping stretches of digital silence
/// strictly longer than `min_gap`. Each kept range is padded by `lead_pad`
/// frames before its first audible sample and `tail_pad` frames after its last
/// (clamped to buffer bounds and merged if padding meets).
pub(crate) fn audible_regions(
    frames: &[[f32; 2]],
    min_gap: usize,
    lead_pad: usize,
    tail_pad: usize,
) -> Vec<std::ops::Range<usize>> {
    if frames.len() <= min_gap {
        return if frames.is_empty() {
            vec![]
        } else {
            std::iter::once(0..frames.len()).collect()
        };
    }
    let mut raw: Vec<std::ops::Range<usize>> = Vec::new();
    let mut i = 0;
    while i < frames.len() {
        while i < frames.len() && !audible(frames[i]) {
            i += 1;
        }
        if i >= frames.len() {
            break;
        }
        let start = i;
        let mut end = i + 1;
        i += 1;
        while i < frames.len() {
            if audible(frames[i]) {
                end = i + 1;
                i += 1;
            } else {
                let gap_start = i;
                while i < frames.len() && !audible(frames[i]) {
                    i += 1;
                }
                if i < frames.len() && i - gap_start <= min_gap {
                    // Short silence stays inside the same region.
                    end = i + 1;
                    i += 1;
                } else {
                    break;
                }
            }
        }
        raw.push(start..end);
    }
    if raw.is_empty() {
        return vec![];
    }
    let last_idx = raw.len() - 1;
    let mut padded: Vec<std::ops::Range<usize>> = Vec::with_capacity(raw.len());
    for (idx, r) in raw.into_iter().enumerate() {
        let start = if idx == 0 && r.start <= min_gap {
            0
        } else {
            r.start.saturating_sub(lead_pad)
        };
        let end = if idx == last_idx && frames.len() - r.end <= min_gap {
            frames.len()
        } else {
            (r.end + tail_pad).min(frames.len())
        };
        if let Some(prev) = padded.last_mut()
            && start <= prev.end
        {
            prev.end = prev.end.max(end);
        } else {
            padded.push(start..end);
        }
    }
    padded
}

/// Finds a beat `f32` whose rounded frame position at `rate` matches `target`,
/// or falls back to the nearest beat at or before `target` (when `prefer_earlier`
/// is true) / at or after `target` (when false).
fn snap_beat_to_frame(
    clock: &Clock,
    rate: u32,
    target: u64,
    min_beat: f32,
    max_beat: f32,
    prefer_earlier: bool,
) -> (f32, u64) {
    let frame_of = |b: f32| (clock.seconds(f64::from(b)) * f64::from(rate)).round() as u64;
    let guess = (clock.beat(target as f64 / f64::from(rate)) as f32).clamp(min_beat, max_beat);
    if frame_of(guess) == target {
        return (guess, target);
    }
    let mut lo = guess;
    let mut hi = guess;
    for _ in 0..8 {
        let next_lo = lo.next_down().max(min_beat);
        let next_hi = hi.next_up().min(max_beat);
        if frame_of(next_lo) == target {
            return (next_lo, target);
        }
        if frame_of(next_hi) == target {
            return (next_hi, target);
        }
        lo = next_lo;
        hi = next_hi;
    }
    let mut b = guess;
    if prefer_earlier {
        while b > min_beat && frame_of(b) > target {
            b = b.next_down().max(min_beat);
        }
    } else {
        while b < max_beat && frame_of(b) < target {
            b = b.next_up().min(max_beat);
        }
    }
    (b, frame_of(b))
}

/// Maps a frame slice `range` inside a print starting at `at` to an exact
/// `(clip_start, clip_length, adjusted_range)` so `Channel::score` schedules
/// the clip on the exact integer frame of the original print.
fn exact_clip_span(
    clock: &Clock,
    at: f32,
    rate: u32,
    frames_len: usize,
    range: std::ops::Range<usize>,
) -> Option<(f32, f32, std::ops::Range<usize>)> {
    let frame_of = |b: f32| (clock.seconds(f64::from(b)) * f64::from(rate)).round() as u64;
    let base_frame = frame_of(at);
    let (c_start, actual_start) = if range.start == 0 {
        (at, base_frame)
    } else {
        let target = base_frame + range.start as u64;
        snap_beat_to_frame(clock, rate, target, at, MAX_BEATS, true)
    };
    if c_start >= MAX_BEATS - 0.01 {
        return None;
    }
    let s_adj = actual_start.saturating_sub(base_frame) as usize;
    let target_end = base_frame + range.end as u64;
    let (c_end, _) = snap_beat_to_frame(
        clock,
        rate,
        target_end,
        (c_start + 0.01).min(MAX_BEATS),
        MAX_BEATS,
        false,
    );
    let mut length = (c_end - c_start).max(0.01).min(MAX_BEATS - c_start);
    // Single-precision addition `c_start + length` can round by 1 ULP from `c_end`.
    for _ in 0..4 {
        let f = frame_of(c_start + length);
        if f == target_end {
            break;
        }
        if f < target_end && c_start + length.next_up() <= MAX_BEATS {
            length = length.next_up();
        } else if f > target_end
            && length.next_down() >= 0.01
            && frame_of(c_start + length.next_down()) >= target_end
        {
            length = length.next_down();
        } else {
            break;
        }
    }
    let actual_end = frame_of(c_start + length);
    let e_adj = (actual_end.saturating_sub(base_frame) as usize)
        .max(range.end)
        .min(frames_len);
    if e_adj <= s_adj {
        return None;
    }
    Some((c_start, length, s_adj..e_adj))
}

/// Converts a printed buffer into one or more clips covering only audible
/// stretches, sharing recordings when two regions are identical.
pub(crate) fn store_clips(
    p: &mut Project,
    name: &str,
    at: f32,
    rate: u32,
    frames: Vec<[f32; 2]>,
) -> Result<Vec<Clip>> {
    ensure!(
        !frames.is_empty() && frames.iter().flatten().all(|s| s.is_finite()),
        "Supply nonempty finite stereo audio"
    );
    // Cover the clip's automatic 1 ms fade-in, 2 ms fade-out and 32-tap sinc kernel.
    let lead_pad = (0.002 * f64::from(rate)).ceil() as usize + 32;
    let tail_pad = (0.003 * f64::from(rate)).ceil() as usize + 32;
    let min_gap = bar_frames(p, rate);
    let regions = audible_regions(&frames, min_gap, lead_pad, tail_pad);
    let clock = p.clock();
    if regions.is_empty() {
        // Long all-silent print: keep one tiny silent clip so callers always get a clip.
        let sample = Sample::from_frames(vec![[0.; 2]; 1], rate)?;
        let index = files::push_or_reuse(p, sample);
        let mut c = Clip::new(name, at, 0.01_f32.min(MAX_BEATS - at).max(0.001));
        c.sample = Some(index);
        return Ok(vec![c]);
    }
    if regions.len() == 1 && regions[0] == (0..frames.len()) {
        let seconds = frames.len() as f64 / f64::from(rate);
        let sample = Sample::from_frames(frames, rate)?;
        let index = files::push_or_reuse(p, sample);
        let end = (clock.beat(clock.seconds(f64::from(at)) + seconds) as f32).min(MAX_BEATS);
        let mut c = Clip::new(name, at, (end - at).max(0.01));
        c.sample = Some(index);
        return Ok(vec![c]);
    }
    let mut clips = Vec::with_capacity(regions.len());
    for range in regions {
        let Some((c_start, c_len, slice)) = exact_clip_span(&clock, at, rate, frames.len(), range)
        else {
            continue;
        };
        let sample = Sample::from_frames(frames[slice].to_vec(), rate)?;
        let index = files::push_or_reuse(p, sample);
        let mut c = Clip::new(name, c_start, c_len);
        c.sample = Some(index);
        clips.push(c);
    }
    if clips.is_empty() {
        let sample = Sample::from_frames(vec![[0.; 2]; 1], rate)?;
        let index = files::push_or_reuse(p, sample);
        let mut c = Clip::new(name, at, 0.01_f32.min(MAX_BEATS - at).max(0.001));
        c.sample = Some(index);
        clips.push(c);
    }
    Ok(clips)
}

/// Stores a frozen track print, cutting >1-bar digital silence into exact-frame
/// spans while keeping one logical `Frozen` state on the track.
pub(crate) fn store_frozen(p: &mut Project, i: usize, frames: Vec<[f32; 2]>) -> Result<()> {
    ensure!(
        !frames.is_empty() && frames.iter().flatten().all(|s| s.is_finite()),
        "Supply nonempty finite stereo audio at 48 kHz"
    );
    let min_gap = bar_frames(p, 48_000);
    // Frozen tracks play raw (no automatic clip fade), so 16 frames of zero
    // padding suffices even when resampled by the 32-tap sinc kernel.
    let regions = audible_regions(&frames, min_gap, 16, 16);
    if regions.is_empty() {
        let index = files::push_or_reuse(p, Sample::from_frames(vec![[0.; 2]; 1], 48_000)?);
        p.tracks[i].frozen = Some(Frozen::single(index));
        return Ok(());
    }
    if regions.len() == 1 && regions[0] == (0..frames.len()) {
        let index = files::push_or_reuse(p, Sample::from_frames(frames, 48_000)?);
        p.tracks[i].frozen = Some(Frozen::single(index));
        return Ok(());
    }
    let mut spans = Vec::with_capacity(regions.len());
    for range in regions {
        let sample = Sample::from_frames(frames[range.clone()].to_vec(), 48_000)?;
        let index = files::push_or_reuse(p, sample);
        spans.push(FrozenSpan {
            start: range.start as u64,
            sample: index,
        });
    }
    p.tracks[i].frozen = Some(Frozen {
        sample: spans[0].sample,
        spans,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{audio, edit};

    fn sine_burst(len: usize, hz: f32, amp: f32) -> Vec<[f32; 2]> {
        (0..len)
            .map(|i| {
                let t = i as f32 / 48_000.;
                let s = (std::f32::consts::TAU * hz * t).sin() * amp;
                [s, s * 0.7]
            })
            .collect()
    }

    #[test]
    fn bounce_and_freeze_null_test_across_tempo_changes_and_tails() -> Result<()> {
        // Tempo ramp + meter change + reverb-like quiet tail + identical repeated riff.
        let mut p = Project {
            bpm: 120.,
            tempo: vec![TempoChange {
                beat: 16.,
                bpm: 96.,
                ramp: true,
            }]
            .into(),
            ..Default::default()
        };
        p.tracks.push(Track::new("Source", Sound::Keys));
        let total = 48_000 * 14; // 14 seconds (~24+ beats)
        let mut full = vec![[0.; 2]; total];
        let riff = sine_burst(48_000, 330., 0.5);
        // Place identical riff at 3s and 10s, plus a quiet -90 dBFS tail after the first.
        full[48_000 * 3..48_000 * 4].copy_from_slice(&riff);
        for (k, f) in full[48_000 * 4..48_000 * 4 + 24_000].iter_mut().enumerate() {
            let decay = 0.000_05 * (1. - k as f32 / 24_000.);
            *f = [decay, -decay];
        }
        full[48_000 * 10..48_000 * 11].copy_from_slice(&riff);
        // Quantize full reference through 24-bit just like a single-clip print.
        let full_ref_sample = Sample::from_frames(full.clone(), 48_000)?;
        let mut full_proj = p.clone();
        full_proj.samples.push(full_ref_sample);
        let end_beat = full_proj.clock().beat(total as f64 / 48_000.) as f32;
        let mut t_full = Track::new("Full", Sound::Audio);
        let mut c_full = Clip::new("Full", 0., end_beat);
        c_full.sample = Some(0);
        t_full.clips.push(c_full);
        full_proj.tracks = vec![t_full];
        let expected = audio::render_range(&full_proj, 0., end_beat, None, false, &|| false)?;

        // Bounced with silence cut.
        let mut cut_proj = p.clone();
        edit::bounce(&mut cut_proj, &[0], "Cut", 0., full.clone())?;
        assert_eq!(cut_proj.tracks[1].clips.len(), 2);
        // First region has tail, second does not -> 2 distinct samples, far shorter than 14s.
        let cut_frames: usize = cut_proj.samples.iter().map(|s| s.frames.len()).sum();
        assert!(cut_frames < 48_000 * 4, "stored {cut_frames} frames");
        cut_proj.tracks.remove(0);
        let actual = audio::render_range(&cut_proj, 0., end_beat, None, false, &|| false)?;
        let n = expected.len().min(actual.len());
        let max_diff = expected[..n]
            .iter()
            .zip(&actual[..n])
            .flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()])
            .fold(0_f32, f32::max);
        assert!(
            max_diff < 1e-6,
            "bounce null test failed: max_diff={max_diff}"
        );

        // Frozen with silence cut.
        let mut frozen_proj = p.clone();
        edit::freeze(&mut frozen_proj, 0, full.clone())?;
        let frozen = frozen_proj.tracks[0].frozen.as_ref().unwrap();
        assert_eq!(frozen.spans.len(), 2);
        let mut unsplit_frozen = p.clone();
        unsplit_frozen
            .samples
            .push(Sample::from_frames(full, 48_000)?);
        unsplit_frozen.tracks[0].frozen = Some(Frozen::single(0));
        let exp_f = audio::render_range(&unsplit_frozen, 0., end_beat, None, false, &|| false)?;
        let act_f = audio::render_range(&frozen_proj, 0., end_beat, None, false, &|| false)?;
        let n = exp_f.len().min(act_f.len());
        let max_diff_f = exp_f[..n]
            .iter()
            .zip(&act_f[..n])
            .flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()])
            .fold(0_f32, f32::max);
        assert_eq!(max_diff_f, 0., "freeze null test failed");
        Ok(())
    }

    #[test]
    fn identical_regions_share_one_recording_and_six_sparse_tracks_fit() -> Result<()> {
        // 6 tracks of 3 minutes (18 min total) with 20 s of playing each -> fits under 2.1 min!
        let mut p = Project {
            bpm: 120.,
            ..Default::default()
        };
        p.tracks.push(Track::new("Src", Sound::Keys));
        let three_min = 48_000 * 180;
        for track_idx in 0..6 {
            let mut buf = vec![[0.; 2]; three_min];
            let riff = sine_burst(48_000 * 10, 220. + track_idx as f32 * 40., 0.4);
            // Two identical 10-second phrases on each track -> should share 1 recording!
            buf[48_000 * 20..48_000 * 30].copy_from_slice(&riff);
            buf[48_000 * 100..48_000 * 110].copy_from_slice(&riff);
            edit::bounce(&mut p, &[0], &format!("Guitar {}", track_idx + 1), 0., buf)?;
            let t = p.tracks.last().unwrap();
            assert_eq!(t.clips.len(), 2);
            // Both clips share the exact same sample index!
            assert_eq!(t.clips[0].sample, t.clips[1].sample);
        }
        let (used_frames, _) = files::used_audio(&p);
        // 6 tracks x 10 s unique (shared across both 10s phrases) = ~60 s (well under 2 min)!
        assert!(
            files::audio_minutes(used_frames) < 1.2,
            "used {:.2} min",
            files::audio_minutes(used_frames)
        );
        // Clips remain editable: move and split work.
        let clip_id = (1, 0);
        let orig_start = p.tracks[1].clips[0].start;
        edit::move_clips(&mut p, &[clip_id], false, 1, orig_start + 4., false)?;
        let pos = p.tracks[1].clips.len() - 1;
        assert!((p.tracks[1].clips[pos].start - (orig_start + 4.)).abs() < 1e-4);
        let mid = p.tracks[1].clips[pos].start + p.tracks[1].clips[pos].length * 0.5;
        edit::split_clips(&mut p, &[(1, pos)], false, &[mid])?;
        assert_eq!(p.tracks[1].clips.len(), 3);
        Ok(())
    }

    #[test]
    fn split_error_messages_name_audio_minutes_separately_from_file_size() {
        let msg = files::audio_limit_message(files::MAX_FRAMES);
        assert!(msg.contains("minutes of recorded audio"), "{msg}");
        let fmsg = files::file_limit_message(200 * 1024 * 1024);
        assert!(fmsg.contains("file size limit"), "{fmsg}");
    }
}
