use super::*;

fn interpolate(m: &[WarpMarker], x: f32, inverse: bool) -> f32 {
    let pair = |v: WarpMarker| {
        if inverse {
            (v.source, v.beat)
        } else {
            (v.beat, v.source)
        }
    };
    let i = m.partition_point(|v| pair(*v).0 < x).clamp(1, m.len() - 1);
    let (a, b) = pair(m[i - 1]);
    let (c, d) = pair(m[i]);
    b + (x - a) * (d - b) / (c - a)
}
pub(crate) fn source(k: &Clock, c: &Clip, b: f32) -> f32 {
    let d = b - c.start;
    if c.time.markers.len() >= 2 {
        return interpolate(&c.time.markers, d, false);
    }
    let s = if let Some(bpm) = c.time.source_bpm {
        d * 60. / bpm
    } else {
        k.span(c.start.into(), b.into()) as f32 / c.time.stretch
    };
    c.offset + s * 2f32.powf(c.semitones / 12.)
}
pub(crate) fn beat(k: &Clock, c: &Clip, s: f32) -> f32 {
    if c.time.markers.len() >= 2 {
        return c.start + interpolate(&c.time.markers, s, true);
    }
    let d = (s - c.offset) / 2f32.powf(c.semitones / 12.);
    if let Some(bpm) = c.time.source_bpm {
        c.start + d * bpm / 60.
    } else {
        k.beat(k.seconds(c.start.into()) + f64::from(d * c.time.stretch)) as f32
    }
}
pub(super) fn piece(p: &Project, c: &Clip, a: f32, b: f32) -> Result<Clip> {
    range(a, b)?;
    ensure!(
        b - a >= 0.01,
        "Leave at least 0.01 beats on each side of a cut"
    );
    let mut out = c.clone();
    let d = a - c.start;
    out.start = a;
    out.length = b - a;
    if a != c.start {
        out.id = ObjectId::new();
        out.fade_in = 0.;
    }
    if b != c.end() {
        out.fade_out = 0.;
    }
    if a != c.start || b != c.end() {
        out.link = None;
    }
    if let Some(i) = c.sample {
        let k = p.clock();
        let pos = source(&k, c, a);
        let wrap = |s: f32, i: usize| {
            let (l, r) = c
                .loop_region
                .map_or((0., p.samples[i].seconds()), |l| (l.start, l.end));
            if c.repeat && s >= r && r > l {
                l + (s - l) % (r - l)
            } else {
                s
            }
        };
        if d != 0. {
            out.offset = wrap(pos, i);
            ensure!(
                out.offset >= 0.,
                "Move the left edge later to stay inside the recording"
            );
            for t in &mut out.takes {
                t.offset = wrap(t.offset + pos - c.offset, t.sample);
            }
            for m in &mut out.time.markers {
                m.beat -= d;
            }
        }
        let len = k.span(a.into(), b.into()) as f32;
        out.fade_in = out.fade_in.min(len);
        out.fade_out = out.fade_out.min(len);
    } else {
        out.notes.retain_mut(|n| {
            let from = n.expression.bend_from;
            let slope = (n.expression.bend_to - from) / n.duration;
            let onset = n.start - d;
            let end = (n.start + n.duration - d).min(b - a);
            n.start = (n.start - d).max(0.);
            n.duration = end - n.start;
            if n.duration >= MIN_NOTE_BEATS {
                if onset < 0. {
                    n.expression.bend_from = (from - onset * slope).clamp(-48., 48.)
                }
                if c.end() > b {
                    n.expression.bend_to = (from + (end - onset) * slope).clamp(-48., 48.)
                }
            }
            n.duration >= MIN_NOTE_BEATS
        });
        out.controls.sort_by(|x, y| x.beat.total_cmp(&y.beat));
        let mut prior = vec![];
        for x in out.controls.iter().filter(|x| x.beat < d) {
            prior.retain(|y: &ControlPoint| y.control != x.control);
            prior.push(*x);
        }
        let original_count = out.controls.len();
        for mut x in prior {
            if let Some(next) = out
                .controls
                .iter()
                .find(|y| y.control == x.control && y.beat >= d)
            {
                if next.beat == d {
                    continue;
                }
                if x.glide {
                    x.value += (next.value - x.value) * (d - x.beat) / (next.beat - x.beat);
                }
            }
            x.beat = d;
            out.controls.push(x);
        }
        // Keep a release point on the left so a ramp still reaches the seam.
        let mut boundary = vec![];
        let cut = b - c.start;
        for next in out.controls.iter().filter(|x| x.beat >= cut) {
            if boundary
                .iter()
                .any(|x: &ControlPoint| x.control == next.control)
            {
                continue;
            }
            if let Some(prev) = out.controls[..original_count]
                .iter()
                .filter(|x| x.control == next.control && x.beat < cut)
                .max_by(|x, y| x.beat.total_cmp(&y.beat))
                && prev.glide
            {
                let fraction = (cut - prev.beat) / (next.beat - prev.beat);
                boundary.push(ControlPoint {
                    beat: b - a,
                    value: prev.value + (next.value - prev.value) * fraction,
                    ..*next
                });
            }
        }
        out.controls.retain_mut(|x| {
            x.beat -= d;
            x.beat >= 0. && x.beat < b - a
        });
        out.controls.extend(boundary);
        out.controls.sort_by(|x, y| x.beat.total_cmp(&y.beat));
    }
    Ok(out)
}
/// Place the first clip at the destination, preserving relative lanes and timing.
pub fn move_clips(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    to: usize,
    at: f32,
    copy: bool,
) -> Result<String> {
    let set = selection(p, ids, grouped)?;
    track(p, to)?;
    let delta = at - clip(p, ids[0])?.start;
    let mut batch = vec![];
    let mut groups = std::collections::HashMap::new();
    for &id in &set {
        let i = (id.0 + to)
            .checked_sub(ids[0].0)
            .context("Choose a higher destination track index")?;
        let mut c = clip(p, id)?.clone();
        let t = track(p, i)?;
        ensure!(
            !t.bus && (t.sound == Sound::Audio) == c.sample.is_some(),
            "Choose a matching audio or MIDI track"
        );
        c.start += delta;
        if copy {
            c.id = ObjectId::new();
            if let Some(g) = c.group {
                c.group = Some(*groups.entry(g.0).or_insert_with(HexId::new));
            }
        }
        batch.push((i, c));
    }
    if !copy {
        remove(p, set)
    }
    for (i, c) in batch {
        p.tracks[i].clips.push(c)
    }
    done(p, if copy { "Copied clips" } else { "Moved clips" }, at)
}
pub(super) fn remove(p: &mut Project, set: BTreeSet<ClipId>) {
    for (i, j) in set.into_iter().rev() {
        p.tracks[i].clips.remove(j);
    }
}
/// Delete selected instances.
pub fn delete_clips(p: &mut Project, ids: &[ClipId], grouped: bool) -> Result<String> {
    let set = selection(p, ids, grouped)?;
    let b = clip(p, ids[0])?.start;
    remove(p, set);
    done(p, "Deleted clips", b)
}
/// Move one edge by a signed beat delta.
pub fn resize_clips(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    left: bool,
    delta: f32,
) -> Result<String> {
    for (i, j) in selection(p, ids, grouped)? {
        let c = &p.tracks[i].clips[j];
        let mut x = piece(
            p,
            c,
            c.start + if left { delta } else { 0. },
            c.end() + if left { 0. } else { delta },
        )?;
        x.id = c.id;
        p.tracks[i].clips[j] = x;
    }
    done(p, "Resized clips", clip(p, ids[0])?.start)
}
/// Retain the intersection with an absolute beat range.
pub fn trim_clips(
    p: &mut Project,
    ids: &[ClipId],
    grouped: bool,
    a: f32,
    b: f32,
) -> Result<String> {
    range(a, b)?;
    for (i, j) in selection(p, ids, grouped)?.into_iter().rev() {
        let c = &p.tracks[i].clips[j];
        if c.start >= b || c.end() <= a {
            p.tracks[i].clips.remove(j);
        } else {
            let id = c.id;
            let kept = piece(p, c, a.max(c.start), b.min(c.end()))?;
            p.tracks[i].clips[j] = Clip { id, ..kept };
        }
    }
    done(p, "Trimmed clips", a)
}
pub(super) fn parts(p: &Project, c: &Clip, cuts: &[f32]) -> Result<Vec<Clip>> {
    let mut v = vec![c.start, c.end()];
    v.extend(cuts.iter().copied().filter(|&x| x > c.start && x < c.end()));
    v.sort_by(f32::total_cmp);
    v.dedup();
    if v.len() == 2 {
        return Ok(vec![c.clone()]);
    }
    v.windows(2).map(|w| piece(p, c, w[0], w[1])).collect()
}
/// Split at absolute beats in any order.
pub fn split_clips(p: &mut Project, ids: &[ClipId], grouped: bool, cuts: &[f32]) -> Result<String> {
    ensure!(
        !cuts.is_empty() && cuts.iter().all(|x| x.is_finite()),
        "Supply cut beats inside the clips"
    );
    let mut count = 0;
    for (i, j) in selection(p, ids, grouped)?.into_iter().rev() {
        let v = parts(p, &p.tracks[i].clips[j], cuts)?;
        count += v.len() - 1;
        p.tracks[i].clips.splice(j..=j, v);
    }
    ensure!(count > 0, "Place a cut inside a selected clip");
    done(p, "Split clips", cuts[0])
}
/// Merge on one track. Supply a 48 kHz mix for incompatible recordings.
pub fn glue(p: &mut Project, ids: &[ClipId], frames: Option<Vec<[f32; 2]>>) -> Result<String> {
    let set = selection(p, ids, false)?;
    let i = ids[0].0;
    ensure!(set.iter().all(|x| x.0 == i), "Select clips from one track");
    let mut v: Vec<_> = set.iter().map(|x| p.tracks[i].clips[x.1].clone()).collect();
    v.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut c = v[0].clone();
    let end = v.iter().map(Clip::end).fold(0., f32::max);
    if let Some(f) = frames {
        c = Clip::new(&c.name, c.start, end - c.start);
        c.sample = Some(store_frames(p, f)?);
    } else if c.sample.is_some() {
        let k = p.clock();
        for w in v.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            ensure!(
                a.sample == b.sample
                    && (a.end() - b.start).abs() < 0.0001
                    && (source(&k, a, a.end()) - b.offset).abs() < 0.0001
                    && a.reverse == b.reverse
                    && a.semitones == b.semitones
                    && a.gain_db == b.gain_db
                    && a.time.stretch == b.time.stretch
                    && a.time.source_bpm == b.time.source_bpm
                    && a.time.pitch == b.time.pitch
                    && a.time.formant == b.time.formant
                    && a.time.mode == b.time.mode
                    && a.time.markers.len() == b.time.markers.len()
                    && a.time
                        .markers
                        .iter()
                        .zip(&b.time.markers)
                        .all(|(x, y)| x.source == y.source
                            && (x.beat + a.start - y.beat - b.start).abs() < 0.0001)
                    && a.repeat == b.repeat
                    && a.loop_region == b.loop_region
                    && a.muted == b.muted
                    && a.fade_out == 0.
                    && b.fade_in == 0.,
                "Supply rendered frames to consolidate different recordings or edits"
            );
            c.fade_out = b.fade_out;
        }
    } else {
        for x in &v[1..] {
            let d = x.start - c.start;
            for mut n in x.notes.iter().copied() {
                n.start += d;
                c.notes.push(n)
            }
            for mut point in x.controls.iter().copied() {
                point.beat += d;
                c.controls.push(point)
            }
        }
    }
    c.length = end - c.start;
    c.controls.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    c.link = None;
    let at = c.start;
    remove(p, set);
    p.tracks[i].clips.push(c);
    done(p, "Glued clips", at)
}
