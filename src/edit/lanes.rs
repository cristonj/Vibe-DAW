use super::*;
/// Insert or remove a tempo point. Ramps arrive at the supplied beat.
pub fn tempo(
    p: &mut Project,
    beat: f32,
    bpm: Option<f32>,
    ramp: bool,
    follow: bool,
) -> Result<String> {
    ensure!(
        (0.0..=MAX_BEATS).contains(&beat) && bpm.is_none_or(|x| BPM.contains(&x)),
        "Use beats 0 to 4096 and BPM 30 to 300"
    );
    if follow {
        let k = p.clock();
        for t in &mut p.tracks {
            for c in &mut t.clips {
                if c.sample.is_some() && c.time.source_bpm.is_none() && c.time.markers.is_empty() {
                    c.time.source_bpm = Some(k.bpm_at(c.start.into()) as f32 * c.time.stretch);
                }
            }
        }
    }
    p.tempo.retain(|x| x.beat != beat);
    if let Some(bpm) = bpm {
        if beat == 0. {
            p.bpm = bpm
        } else {
            p.tempo.push(TempoChange { beat, bpm, ramp });
            p.tempo.sort_by(|x, y| x.beat.total_cmp(&y.beat));
        }
    }
    done(p, "Edited tempo", beat)
}
/// Estimate tempo from tap timestamps in seconds.
pub fn tap_tempo(p: &mut Project, beat: f32, taps: &[f64], follow: bool) -> Result<String> {
    let mut t = tools::Taps::default();
    let bpm = taps
        .iter()
        .map(|&s| t.tap(s))
        .last()
        .flatten()
        .context("Tap at least twice, 0.2 to 2 seconds apart")?;
    tempo(p, beat, Some(bpm), false, follow)
}
/// Set the opening key or insert/remove a key change.
pub fn key(p: &mut Project, beat: f32, key: Option<&str>) -> Result<String> {
    ensure!(
        (0.0..=MAX_BEATS).contains(&beat),
        "Place the key change on the timeline"
    );
    p.keys.retain(|x| x.beat != beat);
    if let Some(k) = key {
        ensure!(
            tools::scale(k).is_some(),
            "Use a major or minor key such as F# minor"
        );
        if beat == 0. {
            p.key = k.into()
        } else {
            p.keys.push(KeyChange {
                beat,
                key: k.into(),
            });
            p.keys.sort_by(|x, y| x.beat.total_cmp(&y.beat))
        }
    }
    done(p, "Edited key", beat)
}
/// Insert points, replacing values and outgoing curves at matching beats.
pub fn write_lane(
    p: &mut Project,
    i: usize,
    target: AutomationTarget,
    points: &[AutomationPoint],
) -> Result<String> {
    track(p, i)?;
    ensure!(
        !points.is_empty()
            && points
                .iter()
                .all(|x| target.range().contains(&x.value) && (0.0..=MAX_BEATS).contains(&x.beat)),
        "Supply automation points on the timeline within {:?}",
        target.range()
    );
    let lane = p.tracks[i].automation.lane_mut(target);
    for &x in points {
        let j = lane.points.partition_point(|y| y.beat < x.beat);
        if lane.points.get(j).is_some_and(|y| y.beat == x.beat) {
            lane.points[j] = x
        } else {
            lane.points.insert(j, x)
        }
    }
    done(p, "Wrote automation", points[0].beat)
}
/// Delete a lane with None, or set its bypass state.
pub fn edit_lane(
    p: &mut Project,
    i: usize,
    target: AutomationTarget,
    bypass: Option<bool>,
) -> Result<String> {
    track(p, i)?
        .automation
        .lane(target)
        .context("Choose an existing lane")?;
    let a = &mut p.tracks[i].automation;
    if let Some(b) = bypass {
        a.lane_mut(target).bypass = b
    } else {
        a.clear(target)
    }
    done(p, "Edited automation", 0.)
}
pub struct LaneTransform {
    pub range: std::ops::Range<f32>,
    pub at: f32,
    pub time_scale: f32,
    pub value_scale: f32,
    pub offset: f32,
    pub copy: bool,
}
/// Copy or move a time range with affine time and value transforms.
pub fn transform_lane(
    p: &mut Project,
    from: usize,
    to: usize,
    target: AutomationTarget,
    x: LaneTransform,
) -> Result<String> {
    range(x.range.start, x.range.end)?;
    ensure!(x.time_scale > 0., "Use a positive time scale");
    track(p, to)?;
    let l = track(p, from)?
        .automation
        .lane(target)
        .context("Choose an existing source lane")?;
    let points: Vec<_> = l
        .points
        .iter()
        .copied()
        .filter(|q| x.range.contains(&q.beat))
        .map(|mut q| {
            q.beat = x.at + (q.beat - x.range.start) * x.time_scale;
            q.value = q.value * x.value_scale + x.offset;
            q
        })
        .collect();
    if !x.copy {
        let a = &mut p.tracks[from].automation;
        let lane = a.lane_mut(target);
        lane.points.retain(|q| !x.range.contains(&q.beat));
        if lane.points.is_empty() {
            a.clear(target)
        }
    }
    write_lane(p, to, target, &points)
}
/// Simplify straight segments while preserving curved and held sections.
pub fn thin_lane(
    p: &mut Project,
    i: usize,
    target: AutomationTarget,
    tolerance: f32,
) -> Result<String> {
    ensure!(tolerance >= 0., "Use a nonnegative thinning tolerance");
    track(p, i)?
        .automation
        .lane(target)
        .context("Choose an existing lane")?;
    let l = p.tracks[i].automation.lane_mut(target);
    let mut out: Vec<AutomationPoint> = vec![];
    for &q in &l.points {
        while let [.., a, b] = out.as_slice() {
            if a.curve != Curve::Linear || b.curve != Curve::Linear {
                break;
            }
            let estimate = a.value + (q.value - a.value) * (b.beat - a.beat) / (q.beat - a.beat);
            if (estimate - b.value).abs() > tolerance {
                break;
            }
            out.pop();
        }
        out.push(q)
    }
    l.points = out.into();
    done(p, "Thinned automation", 0.)
}
