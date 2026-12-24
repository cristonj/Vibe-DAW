use super::*;
use clips::{beat, piece, source};
fn audio(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    label: &str,
    mut f: impl FnMut(&mut Clip) -> Result<()>,
) -> Result<String> {
    change(p, ids, grouped, label, |c| {
        ensure!(c.sample.is_some(), "Select only audio clips");
        f(c)
    })
}
/// Set name for the selection.
pub fn rename_clips(p: &mut Project, ids: &[ClipId], grouped: bool, value: &str) -> Result<String> {
    change(p, ids, grouped, "Renamed clips", |c| {
        c.name = value.into();
        Ok(())
    })
}
/// Mute or unmute the selection.
pub fn mute_clips(p: &mut Project, ids: &[ClipId], grouped: bool, value: bool) -> Result<String> {
    change(p, ids, grouped, "Changed clip mute", |c| {
        c.muted = value;
        Ok(())
    })
}
/// Set tint for the selection.
pub fn colour_clips(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    value: Option<[u8; 3]>,
) -> Result<String> {
    change(p, ids, grouped, "Coloured clips", |c| {
        c.tint = value;
        Ok(())
    })
}
/// Set gain in dB.
pub fn set_gain(p: &mut Project, ids: &[ClipId], grouped: bool, value: f32) -> Result<String> {
    ensure!(
        (-60.0..=12.).contains(&value),
        "Set clip gain between -60 and +12 dB"
    );
    audio(p, ids, grouped, "Changed gain", |c| {
        c.gain_db = value;
        Ok(())
    })
}
/// Set offset for the selection.
pub fn set_offset(p: &mut Project, ids: &[ClipId], grouped: bool, value: f32) -> Result<String> {
    ensure!(
        (0.0..=8192.).contains(&value),
        "Use a source offset between 0 and 8192 seconds"
    );
    audio(p, ids, grouped, "Changed source offset", |c| {
        for marker in &mut c.time.markers {
            marker.source += value - c.offset;
        }
        c.offset = value;
        Ok(())
    })
}
/// Set reverse for the selection.
pub fn set_reverse(p: &mut Project, ids: &[ClipId], grouped: bool, value: bool) -> Result<String> {
    audio(p, ids, grouped, "Changed playback direction", |c| {
        c.reverse = value;
        Ok(())
    })
}
/// Set repeat for the selection.
pub fn set_repeat(p: &mut Project, ids: &[ClipId], grouped: bool, value: bool) -> Result<String> {
    audio(p, ids, grouped, "Changed repeat", |c| {
        c.repeat = value;
        Ok(())
    })
}
/// Set loop region for the selection.
pub fn set_loop_region(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    value: Option<LoopRegion>,
) -> Result<String> {
    if let Some(region) = value {
        for id in selection(p, ids, grouped)? {
            let s = &p.samples[sample(p, clip(p, id)?)?];
            ensure!(
                region.start >= 0.
                    && region.end <= s.seconds()
                    && region.end - region.start >= 0.001
                    && (0.0..=(region.end - region.start) / 2.).contains(&region.crossfade),
                "Keep the loop inside the recording and the crossfade within half its length"
            );
        }
    }
    audio(p, ids, grouped, "Changed source loop", |c| {
        c.loop_region = value;
        Ok(())
    })
}
/// Set semitones for the selection.
pub fn set_semitones(p: &mut Project, ids: &[ClipId], grouped: bool, value: f32) -> Result<String> {
    ensure!(
        (-36.0..=36.).contains(&value),
        "Use a tape shift between -36 and 36 semitones"
    );
    audio(p, ids, grouped, "Changed tape speed", |c| {
        c.semitones = value;
        Ok(())
    })
}
/// Replace the complete non-destructive time and pitch treatment.
pub fn set_treatment(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    value: Treatment,
) -> Result<String> {
    audio(p, ids, grouped, "Changed time treatment", |c| {
        c.time = value.clone();
        Ok(())
    })
}
/// Set fade lengths in seconds.
pub fn set_fades(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    head: f32,
    tail: f32,
) -> Result<String> {
    ensure!(
        (0.0..=8192.).contains(&head) && (0.0..=8192.).contains(&tail),
        "Use fade lengths from 0 to 8192 seconds"
    );
    audio(p, ids, grouped, "Set fades", |c| {
        c.fade_in = head;
        c.fade_out = tail;
        Ok(())
    })
}
/// Replace the recording and discard its previous source mapping.
pub fn replace_audio(p: &mut Project, ids: &[ClipId], index: usize) -> Result<String> {
    ensure!(
        index < p.samples.len(),
        "Choose a recording in the sample pool"
    );
    audio(p, ids, false, "Replaced recording", |c| {
        c.sample = Some(index);
        c.offset = 0.;
        c.time = Treatment::default();
        c.loop_region = None;
        Ok(())
    })
}
/// Stretch the audible source range to an exact beat count.
pub fn fit_beats(p: &mut Project, ids: &[ClipId], length: f32) -> Result<String> {
    let k = p.clock();
    for (i, j) in selection(p, ids, false)? {
        let c = &mut p.tracks[i].clips[j];
        let index = c.sample.context("Select audio to stretch")?;
        let end = source(&k, c, c.end()).min(p.samples[index].seconds());
        let start = source(&k, c, c.start);
        ensure!(
            end > start && length >= 0.01,
            "Select audible material and a positive target length"
        );
        c.time.markers = vec![
            WarpMarker {
                source: start,
                beat: 0.,
            },
            WarpMarker {
                source: end,
                beat: length,
            },
        ]
        .into();
        c.length = length;
    }
    done(p, "Fitted audio", clip(p, ids[0])?.start)
}
/// Fit through the end of the requested number of local bars.
pub fn fit_bars(p: &mut Project, ids: &[ClipId], bars: u32) -> Result<String> {
    ensure!((1..=16384).contains(&bars), "Choose 1 to 16384 bars");
    for id in selection(p, ids, false)? {
        let a = clip(p, id)?.start;
        fit_beats(p, &[id], p.meter.bar_start(p.meter.bar_at(a) + bars) - a)?;
    }
    done(p, "Fitted audio", clip(p, ids[0])?.start)
}
/// Insert, move or delete a marker. The first insertion pins the clip edges.
pub fn warp_marker(
    p: &mut Project,
    id: ClipId,
    index: Option<usize>,
    point: Option<WarpMarker>,
) -> Result<String> {
    let k = p.clock();
    audio(p, &[id], false, "Edited warp markers", |c| {
        if let Some(i) = index {
            ensure!(i < c.time.markers.len(), "Choose an existing warp marker");
            c.time.markers.remove(i);
        }
        if let Some(m) = point {
            if c.time.markers.is_empty() {
                let end = source(&k, c, c.end());
                c.time.markers = vec![
                    WarpMarker {
                        source: c.offset,
                        beat: 0.,
                    },
                    WarpMarker {
                        source: end,
                        beat: c.length,
                    },
                ]
                .into();
            }
            c.time.markers.retain(|x| x.beat != m.beat);
            c.time.markers.push(m);
            c.time.markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        } else if c.time.markers.len() == 1 {
            c.time.markers.clear()
        }
        Ok(())
    })
}
/// Pin detected or supplied source seconds to consecutive quarter notes.
pub fn warp_tempo(p: &mut Project, id: ClipId, seconds: Option<&[f32]>) -> Result<String> {
    let c = clip(p, id)?;
    let s = &p.samples[sample(p, c)?];
    let times = if let Some(v) = seconds {
        v.to_vec()
    } else {
        analysis::tempo(&s.frames, s.rate, Some(p.bpm))
            .context("Supply beat seconds for this recording")?
            .beats
    };
    ensure!(times.len() >= 2, "Supply at least two beat positions");
    let markers = times
        .iter()
        .enumerate()
        .map(|(i, &source)| WarpMarker {
            source,
            beat: i as f32,
        })
        .collect::<Vec<_>>();
    audio(p, &[id], false, "Warped to tempo", |c| {
        c.time.markers = markers.clone().into();
        c.offset = markers[0].source;
        Ok(())
    })
}
pub(super) fn attacks(p: &Project, id: ClipId) -> Result<Vec<f32>> {
    let c = clip(p, id)?;
    let s = &p.samples[sample(p, c)?];
    let k = p.clock();
    let mut v: Vec<_> = analysis::transients(&s.frames, s.rate, 0.5)
        .iter()
        .map(|x| {
            beat(
                &k,
                c,
                if c.reverse {
                    s.seconds() - x.second
                } else {
                    x.second
                },
            )
        })
        .filter(|&b| b >= c.start && b < c.end())
        .collect();
    v.sort_by(f32::total_cmp);
    Ok(v)
}
/// Apply a single guide's timing corrections to all aligned recordings.
pub fn quantize_audio(
    p: &mut Project,
    ids: &[ClipId],
    guide: ClipId,
    grid: f32,
    strength: f32,
    swing: f32,
) -> Result<String> {
    let hits = attacks(p, guide)?;
    quantize_attacks(p, ids, &hits, grid, strength, swing)
}
/// Pin absolute attack beats, coalescing attacks that land on one grid line.
pub fn quantize_attacks(
    p: &mut Project,
    ids: &[ClipId],
    hits: &[f32],
    grid: f32,
    strength: f32,
    swing: f32,
) -> Result<String> {
    unit(strength)?;
    unit(swing)?;
    ensure!(
        grid >= 0.001 && grid.is_finite() && !hits.is_empty(),
        "Supply attacks and a positive grid"
    );
    let k = p.clock();
    audio(p, ids, false, "Quantized attacks", |c| {
        let mut m = vec![WarpMarker {
            source: source(&k, c, c.start),
            beat: 0.,
        }];
        for &b in hits {
            let target = b + (snap(b, grid, swing) - b) * strength - c.start;
            if b > c.start && b < c.end() && target > m.last().unwrap().beat && target < c.length {
                m.push(WarpMarker {
                    source: source(&k, c, b),
                    beat: target,
                });
            }
        }
        m.push(WarpMarker {
            source: source(&k, c, c.end()),
            beat: c.length,
        });
        c.time.markers = m.into();
        Ok(())
    })
}
/// Crossfade a pair, extending adjacent edges into available handles.
pub fn crossfade(p: &mut Project, left: ClipId, right: ClipId, seconds: f32) -> Result<String> {
    let a = clip(p, left)?.clone();
    let b = clip(p, right)?.clone();
    let k = p.clock();
    let s = sample(p, &a)?;
    sample(p, &b)?;
    ensure!(
        seconds > 0. && a.start < b.start && a.end() <= b.end() && b.start <= a.end() + 0.00001,
        "Select adjacent or overlapping audio in order and a positive fade"
    );
    let join = k.seconds(b.start.into());
    let end = k.seconds(a.end().into());
    let need = (seconds as f64 - (end - join)).max(0.);
    let avail = (k.seconds(beat(&k, &a, p.samples[s].seconds()).into()) - end).max(0.);
    let extra = need.min(avail);
    let x = k.beat(end + extra) as f32;
    let y = k.beat(join - (need - extra)) as f32;
    ensure!(
        x <= b.end() && y >= a.start && source(&k, &b, y) >= -0.00001,
        "Shorten the fade or leave more source audio at the join"
    );
    let mut l = piece(p, &a, a.start, x)?;
    let mut r = piece(p, &b, y, b.end())?;
    r.id = b.id;
    l.fade_out = seconds;
    r.fade_in = seconds;
    p.tracks[left.0].clips[left.1] = l;
    p.tracks[right.0].clips[right.1] = r;
    done(p, "Crossfaded clips", y)
}
/// Measure only the selected source interval and set absolute gain.
pub fn normalize(p: &mut Project, ids: &[ClipId], target: f32, lufs: bool) -> Result<String> {
    let k = p.clock();
    for (i, j) in selection(p, ids, false)? {
        let c = &p.tracks[i].clips[j];
        let s = &p.samples[sample(p, c)?];
        let idx = |b| (source(&k, c, b) * s.rate as f32) as usize;
        let (a, b) = (idx(c.start), idx(c.end()).min(s.frames.len()));
        ensure!(a < b, "Move the clip offset inside the recording");
        let frames = if c.reverse {
            &s.frames[s.frames.len() - b..s.frames.len() - a]
        } else {
            &s.frames[a..b]
        };
        let level = analysis::levels(frames, s.rate);
        let value = if lufs { level.lufs } else { level.peak_dbfs }
            .context("Choose non-silent audio long enough to measure")?;
        let gain = target - value;
        ensure!(
            (-60.0..=12.).contains(&gain),
            "“{}” would need {gain:+.1} dB, and a clip can change by -60 to +12 dB. The loudest target it reaches is {:.1}.",
            c.name,
            value + 12.
        );
        p.tracks[i].clips[j].gain_db = gain;
    }
    done(p, "Normalized audio", clip(p, ids[0])?.start)
}
/// Report silent intervals in absolute beats.
pub fn gaps(p: &Project, id: ClipId, db: f32, min: f32) -> Result<Vec<(f32, f32)>> {
    ensure!(
        min > 0. && db.is_finite(),
        "Use a finite dB threshold and positive minimum seconds"
    );
    let c = clip(p, id)?;
    let s = &p.samples[sample(p, c)?];
    let k = p.clock();
    let mut v: Vec<_> = analysis::silences(&s.frames, s.rate, db, min)
        .into_iter()
        .filter_map(|(a, b)| {
            let (a, b) = if c.reverse {
                (s.seconds() - b, s.seconds() - a)
            } else {
                (a, b)
            };
            let x = beat(&k, c, a).max(c.start);
            let y = beat(&k, c, b).min(c.end());
            (x < y).then_some((x, y))
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(v)
}
/// Drop silent spans, leaving padding and short fades in seconds.
pub fn strip_silence(
    p: &mut Project,
    ids: &[ClipId],
    db: f32,
    min: f32,
    pad: f32,
    fade: f32,
) -> Result<String> {
    ensure!(
        pad >= 0. && fade >= 0.,
        "Use nonnegative pad and fade seconds"
    );
    let set = selection(p, ids, false)?;
    let at = clip(p, ids[0])?.start;
    let k = p.clock();
    for (i, j) in set.into_iter().rev() {
        let c = &p.tracks[i].clips[j];
        let mut start = c.start;
        let mut kept = vec![];
        let mut emit = |a, b| -> Result<()> {
            if b - a >= 0.01 {
                let mut x = piece(p, c, a, b)?;
                let f = fade.min(k.span(a.into(), b.into()) as f32 / 2.);
                if a > c.start {
                    x.fade_in = f
                }
                if b < c.end() {
                    x.fade_out = f
                }
                kept.push(x);
            }
            Ok(())
        };
        for (a, b) in gaps(p, (i, j), db, min)? {
            let x = k.beat(k.seconds(a.into()) + pad as f64) as f32;
            let y = k.beat(k.seconds(b.into()) - pad as f64) as f32;
            if y > x {
                if a > c.start {
                    emit(start, x)?
                }
                start = if b == c.end() { b } else { y };
            }
        }
        emit(start, c.end())?;
        p.tracks[i].clips.splice(j..=j, kept);
    }
    done(p, "Stripped silence", at)
}
