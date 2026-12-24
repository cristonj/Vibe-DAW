use super::*;
/// A cheap copy-on-write clipboard for use within one project.
#[derive(Clone)]
pub struct Section {
    song: Project,
    tracks: Vec<usize>,
    a: f32,
    b: f32,
}
/// Capture an interval. An empty track selection means all tracks.
pub fn copy_section(p: &Project, ids: &[usize], a: f32, b: f32) -> Result<Section> {
    range(a, b)?;
    Ok(Section {
        song: p.clone(),
        tracks: tracks(p, ids)?,
        a,
        b,
    })
}
/// Capture and remove an interval.
pub fn cut_section(
    p: &mut Project,
    ids: &[usize],
    a: f32,
    b: f32,
    ripple: bool,
) -> Result<Section> {
    let s = copy_section(p, ids, a, b)?;
    delete_section(p, ids, a, b, ripple)?;
    Ok(s)
}
fn splice(
    p: &mut Project,
    ids: &[usize],
    a: f32,
    b: f32,
    width: f32,
    src: Option<&Section>,
) -> Result<String> {
    let v = tracks(p, ids)?;
    let delta = a + width - b;
    if let Some(s) = src {
        ensure!(
            s.tracks.len() == v.len(),
            "Select as many destination tracks as copied tracks"
        );
    }
    let map = |x: f32| {
        if x < a {
            Some(x)
        } else if x >= b {
            Some(x + delta)
        } else {
            None
        }
    };
    for (n, &i) in v.iter().enumerate() {
        let mut out = vec![];
        let t = &p.tracks[i];
        let mut automation = t.automation.clone();
        for c in &t.clips {
            for mut x in clips::parts(p, c, &[a, b])? {
                if let Some(start) = map(x.start) {
                    x.start = start;
                    out.push(x)
                }
            }
        }
        ripple(&mut automation, map);
        if let Some(s) = src {
            let from = &s.song.tracks[s.tracks[n]];
            for c in &from.clips {
                if c.start < s.b && c.end() > s.a {
                    let mut x = clips::piece(&s.song, c, c.start.max(s.a), c.end().min(s.b))?;
                    x.start = a + (x.start - s.a);
                    // A cut may have been followed by sample-pool compaction.
                    // Resolve the original recordings by identity before validating the paste.
                    let mut remap = |index: &mut usize| {
                        let sample = &s.song.samples[*index];
                        *index = p
                            .samples
                            .iter()
                            .position(|other| std::sync::Arc::ptr_eq(other, sample))
                            .unwrap_or_else(|| {
                                p.samples.push(sample.clone());
                                p.samples.len() - 1
                            });
                    };
                    if let Some(index) = &mut x.sample {
                        remap(index)
                    }
                    for take in &mut x.takes {
                        remap(&mut take.sample)
                    }
                    x.id = ObjectId::new();
                    out.push(x)
                }
            }
            place(&mut automation, &from.automation, s.a..s.b, a);
        }
        out.sort_by(|x, y| x.start.total_cmp(&y.start));
        p.tracks[i].clips = out.into();
        p.tracks[i].automation = automation;
    }
    if v.len() == p.tracks.len() {
        ripple(&mut p.master_automation, map);
        if let Some(s) = src {
            let from = &s.song.master_automation;
            place(&mut p.master_automation, from, s.a..s.b, a);
        }
        let resume_bpm = p.clock().bpm_at(b.into()) as f32;
        let resume_key = p.key_at(b).to_owned();
        let before = p.meter.signature_at(a);
        let after = p.meter.signature_at(b);
        let mut meters: Vec<_> = p
            .meter
            .changes()
            .iter()
            .filter_map(|m| map(m.start).map(|x| (x, m.signature)))
            .collect();
        if width > 0. {
            meters.push((a, src.map_or(before, |s| s.song.meter.signature_at(s.a))))
        }
        if a + width < MAX_BEATS {
            meters.push((a + width, after))
        }
        macro_rules! timeline {
            ($list:ident,$field:ident,$refresh:expr) => {
                p.$list.retain_mut(|q| {
                    if let Some(y) = map(q.$field) {
                        q.$field = y;
                        true
                    } else {
                        false
                    }
                });
                if let Some(s) = src {
                    for q in s
                        .song
                        .$list
                        .iter()
                        .filter(|q| (s.a..s.b).contains(&q.$field))
                    {
                        let mut x = (*q).clone();
                        x.$field = a + (q.$field - s.a);
                        ($refresh)(&mut x);
                        p.$list.push(x);
                    }
                }
                p.$list.sort_by(|x, y| x.$field.total_cmp(&y.$field));
            };
        }
        timeline!(cues, start, |c: &mut Cue| c.id = ObjectId::new());
        timeline!(keys, beat, |_: &mut KeyChange| {});
        timeline!(tempo, beat, |_: &mut TempoChange| {});
        // A section can start halfway through a key or tempo region. Carry
        // that state across the splice as well as the explicit changes.
        if let Some(s) = src {
            restore_state(
                p,
                a,
                s.song.clock().bpm_at(s.a.into()) as f32,
                s.song.key_at(s.a),
            );
        }
        if a + width < MAX_BEATS && (src.is_some() || b > a) {
            restore_state(p, a + width, resume_bpm, &resume_key);
        }
        if let Some(s) = src {
            meters.extend(
                s.song
                    .meter
                    .changes()
                    .iter()
                    .filter(|m| m.start > s.a && m.start < s.b)
                    .map(|m| (a + (m.start - s.a), m.signature)),
            )
        }
        meters.sort_by(|x, y| x.0.total_cmp(&y.0));
        meters.dedup_by(|x, y| x.0 == y.0);
        meters.dedup_by(|x, y| x.1 == y.1);
        p.meter = MeterMap::from_starts(meters)
            .context("Align section boundaries to complete bars across meter changes")?;
        if delta != 0. {
            let shift = |x| map(x).unwrap_or(a);
            p.loop_start = shift(p.loop_start);
            p.loop_end = shift(p.loop_end).max(p.loop_start + 0.25);
        }
    }
    done(p, "Edited section", a)
}
fn restore_state(p: &mut Project, at: f32, bpm: f32, key: &str) {
    if !p.tempo.iter().any(|x| x.beat == at)
        && (p.clock().bpm_at(at.into()) as f32 - bpm).abs() > 0.0001
    {
        let i = p.tempo.partition_point(|x| x.beat < at);
        p.tempo.insert(
            i,
            TempoChange {
                beat: at,
                bpm,
                ramp: false,
            },
        );
    }
    if p.key_at(at) != key && !p.keys.iter().any(|x| x.beat == at) {
        let i = p.keys.partition_point(|x| x.beat < at);
        p.keys.insert(
            i,
            KeyChange {
                beat: at,
                key: key.into(),
            },
        );
    }
}
/// Overwrite an interval or insert a copy before existing material.
pub fn paste_section(
    p: &mut Project,
    ids: &[usize],
    at: f32,
    s: &Section,
    ripple: bool,
) -> Result<String> {
    let width = s.b - s.a;
    range(at, at + width)?;
    splice(
        p,
        ids,
        at,
        if ripple { at } else { at + width },
        width,
        Some(s),
    )
}
/// Clear a range and optionally close the gap.
pub fn delete_section(
    p: &mut Project,
    ids: &[usize],
    a: f32,
    b: f32,
    ripple: bool,
) -> Result<String> {
    range(a, b)?;
    splice(p, ids, a, b, if ripple { 0. } else { b - a }, None)
}
/// Repeat the selected range immediately after itself.
pub fn duplicate_section(
    p: &mut Project,
    ids: &[usize],
    a: f32,
    b: f32,
    ripple: bool,
) -> Result<String> {
    let s = copy_section(p, ids, a, b)?;
    paste_section(p, ids, b, &s, ripple)
}
/// Insert positive or remove negative counts of whole bars.
pub fn ripple_bars(p: &mut Project, bar: u32, count: i32) -> Result<String> {
    ensure!(
        (1..=p.meter.bar_before(MAX_BEATS)).contains(&bar)
            && count != 0
            && count.unsigned_abs() <= 16384,
        "Choose an existing bar and a nonzero bar count"
    );
    let a = p.meter.bar_start(bar);
    if count < 0 {
        delete_section(
            p,
            &[],
            a,
            p.meter.bar_start(bar + count.unsigned_abs()),
            true,
        )
    } else {
        let width = p.meter.signature_at(a).length() * count as f32;
        range(a, a + width)?;
        splice(p, &[], a, a, width, None)
    }
}

#[test]
fn cut_audio_survives_pool_compaction() -> Result<()> {
    let mut p = Project::default();
    let sample = Sample::from_frames(vec![[0.1; 2]; 4800], 48000)?;
    p.samples.push(sample.clone());
    let mut t = Track::new("Take", Sound::Audio);
    let mut c = Clip::new("Take", 0., 1.);
    c.sample = Some(0);
    t.clips.push(c);
    p.tracks.push(t);
    let data = cut_section(&mut p, &[], 0., 4., false)?;
    crate::files::compact(&mut p);
    assert!(p.samples.is_empty());
    paste_section(&mut p, &[], 4., &data, false)?;
    assert!(std::sync::Arc::ptr_eq(&p.samples[0], &sample));
    p.validate()
}
/// Move points with the music around them. Points in removed time go.
fn ripple(a: &mut Automation, map: impl Fn(f32) -> Option<f32>) {
    let targets: Vec<_> = a.lanes().map(|l| l.target).collect();
    for target in targets {
        let lane = a.lane_mut(target);
        lane.points.retain_mut(|x| match map(x.beat) {
            Some(y) => {
                x.beat = y;
                true
            }
            None => false,
        });
        if lane.points.is_empty() {
            a.clear(target)
        }
    }
}
/// Add the points of a copied range where it is pasted.
fn place(a: &mut Automation, from: &Automation, range: std::ops::Range<f32>, at: f32) {
    for l in from.lanes() {
        for q in l.points.iter().filter(|q| range.contains(&q.beat)) {
            let dest = a.lane_mut(l.target);
            dest.bypass = l.bypass;
            dest.points.push(AutomationPoint {
                beat: at + (q.beat - range.start),
                ..*q
            });
            dest.points.sort_by(|x, y| x.beat.total_cmp(&y.beat));
        }
    }
}
