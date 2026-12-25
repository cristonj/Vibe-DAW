//! Patterns that hold the whole rack. One pattern is a set of linked clips, a
//! part for each track it uses, that start together and are equally long. Its
//! places in the song are ordinary clips, so every other tool works on them.
//! Only the list of parts is kept apart, among the song's extensions.
use super::{links::content, *};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

const KEY: &str = "org.vibedaw.rack-patterns";
pub const MAX_RACKS: usize = 256;
pub(super) const NEAR: f32 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Part {
    track: HexId,
    link: HexId,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RackPattern {
    pub id: HexId,
    pub name: String,
    /// In beats.
    pub length: f32,
    pub parts: Vec<Part>,
}
impl RackPattern {
    fn owns(&self, t: &Track, c: &Clip) -> bool {
        c.link.is_some_and(|link| {
            self.parts.contains(&Part {
                track: t.id.into(),
                link,
            })
        })
    }
    /// Whether one of its parts is this phrase.
    pub fn has(&self, link: HexId) -> bool {
        self.parts.iter().any(|x| x.link == link)
    }
    fn link(&self, t: &Track) -> Option<HexId> {
        let track = HexId::from(t.id);
        self.parts.iter().find(|x| x.track == track).map(|x| x.link)
    }
    /// The clips that belong to it.
    fn clips<'a>(&'a self, p: &'a Project) -> impl Iterator<Item = (ClipId, &'a Clip)> {
        p.tracks.iter().enumerate().flat_map(move |(i, t)| {
            let ours = move |(j, c): (usize, &'a Clip)| self.owns(t, c).then_some(((i, j), c));
            t.clips.iter().enumerate().filter_map(ours)
        })
    }
    /// Where it plays, in order.
    pub fn places(&self, p: &Project) -> Vec<f32> {
        let mut all: Vec<f32> = self.clips(p).map(|(_, c)| c.start).collect();
        all.sort_by(f32::total_cmp);
        all.dedup_by(|a, b| (*a - *b).abs() < NEAR);
        all
    }
    /// Its clips at one of those places.
    pub fn clips_at(&self, p: &Project, start: f32) -> Vec<ClipId> {
        let here = |(id, c): (ClipId, &Clip)| ((c.start - start).abs() < NEAR).then_some(id);
        self.clips(p).filter_map(here).collect()
    }
    /// What a part plays, from a copy in the song or one that was put aside.
    fn source(&self, p: &Project, link: HexId) -> Option<Clip> {
        let ours = |c: &&Clip| c.link == Some(link);
        let song = p.tracks.iter().flat_map(|t| t.clips.iter());
        song.chain(&p.patterns).find(ours).cloned()
    }
}

/// Every rack pattern in the song, in the order they were made.
pub fn rack_patterns(p: &Project) -> Vec<RackPattern> {
    let kept = p.extensions.as_ref().and_then(|all| all.get(KEY));
    kept.and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}
/// The phrases that rack patterns are made of.
pub(super) fn rack_links(p: &Project) -> HashSet<HexId> {
    let all = rack_patterns(p);
    all.iter().flat_map(|r| &r.parts).map(|x| x.link).collect()
}
/// How long each of those phrases has to be.
pub(super) fn rack_lengths(p: &Project) -> HashMap<HexId, f32> {
    let mut all = HashMap::new();
    for r in rack_patterns(p) {
        all.extend(r.parts.iter().map(|x| (x.link, r.length)));
    }
    all
}
fn keep(p: &mut Project, all: &[RackPattern]) -> Result<()> {
    ensure!(
        all.len() <= MAX_RACKS,
        "This song has {MAX_RACKS} patterns, which is the most it can hold"
    );
    let map = Arc::make_mut(p.extensions.get_or_insert_default());
    if all.is_empty() {
        map.remove(KEY);
    } else {
        map.insert(KEY.into(), serde_json::to_value(all)?);
    }
    if map.is_empty() {
        p.extensions = None;
    }
    Ok(())
}
fn find(all: &[RackPattern], id: HexId) -> Result<usize> {
    let at = all.iter().position(|r| r.id == id);
    at.context("This pattern is gone")
}
fn plays(t: &Track) -> bool {
    !t.bus && t.sound != Sound::Audio && t.frozen.is_none()
}
fn unused_name(p: &Project, all: &[RackPattern], stem: &str, first: usize) -> String {
    let taken = |name: &str| {
        all.iter().any(|r| r.name == name)
            || p.tracks
                .iter()
                .flat_map(|t| &t.clips)
                .any(|c| c.name == name)
            || p.patterns.iter().any(|c| c.name == name)
    };
    (first..)
        .map(|n| format!("{stem} {n}"))
        .find(|name| !taken(name))
        .unwrap()
}
/// The clips at one place are picked, moved and cut together.
fn tie(p: &mut Project, r: &RackPattern, start: f32) {
    let ids = r.clips_at(p, start);
    let known = ids.iter().find_map(|&(i, j)| p.tracks[i].clips[j].group);
    let group = known.unwrap_or_else(HexId::new);
    for (i, j) in ids {
        p.tracks[i].clips[j].group = Some(group);
    }
}
/// The clip that the copy at `start` has on a track. Fails when the track has
/// any other clip there, so that an edit of the pattern never reaches it.
fn part_at(p: &Project, r: &RackPattern, start: f32, i: usize) -> Result<Option<usize>> {
    let t = track(p, i)?;
    ensure!(t.frozen.is_none(), "Unfreeze {} first", t.name);
    let mut found = None;
    for (j, c) in t.clips.iter().enumerate() {
        if c.start >= start + r.length - NEAR || c.end() <= start + NEAR {
            continue;
        }
        let ours =
            r.owns(t, c) && (c.start - start).abs() < NEAR && (c.length - r.length).abs() < NEAR;
        ensure!(
            ours && found.is_none(),
            "{} has a clip here that is not part of {}. Move it, or edit it in Bars of the song",
            t.name,
            r.name
        );
        found = Some(j);
    }
    Ok(found)
}
/// Gives every copy of a clip what it now plays.
fn share(p: &mut Project, (i, j): ClipId) {
    let src = p.tracks[i].clips[j].clone();
    if src.link.is_none() {
        return;
    }
    for (n, t) in p.tracks.iter_mut().enumerate() {
        for k in 0..t.clips.len() {
            let c = &t.clips[k];
            // `sync_links` settles a copy of another length.
            let alike = c.link == src.link && (c.length - src.length).abs() < NEAR;
            if (n, k) != (i, j) && alike {
                content(&mut t.clips[k], &src);
            }
        }
    }
}

/// Whether no track that can play a pattern has a clip in these beats.
fn free(p: &Project, start: f32, length: f32) -> bool {
    let over = |c: &Clip| c.start < start + length - NEAR && c.end() > start + NEAR;
    let mut clips = p.tracks.iter().filter(|t| plays(t)).flat_map(|t| &t.clips);
    start + length <= MAX_BEATS && !clips.any(over)
}
/// The first bar from `beat` on where the whole rack is free this long.
pub fn room_for_rack_pattern(p: &Project, beat: f32, length: f32) -> Result<f32> {
    (p.meter.bar_at(beat)..=p.meter.bar_before(MAX_BEATS))
        .map(|bar| p.meter.bar_start(bar))
        .find(|&start| free(p, start, length))
        .context("No room for this pattern")
}

/// An empty pattern, and the first bar from `beat` on where the whole rack has
/// room for it.
pub fn new_rack_pattern(p: &mut Project, beat: f32, bars: u32) -> Result<(HexId, f32)> {
    let mut all = rack_patterns(p);
    let last = p.meter.bar_before(MAX_BEATS);
    let (start, length) = (p.meter.bar_at(beat)..=last)
        .map(|bar| {
            let start = p.meter.bar_start(bar);
            (start, p.meter.bar_end(bar + bars.max(1) - 1) - start)
        })
        .find(|&(start, length)| free(p, start, length))
        .context("No room for another pattern")?;
    let r = RackPattern {
        id: HexId::new(),
        name: unused_name(p, &all, "Pattern", 1),
        length,
        parts: vec![],
    };
    let id = r.id;
    all.push(r);
    keep(p, &all)?;
    Ok((id, start))
}

/// Set or clear one step of a pattern, at a beat counted from its start. Every
/// copy changes. A track without a part gets one wherever the pattern plays.
/// A clip that is not part of the pattern is never changed.
pub fn set_pattern_step(
    p: &mut Project,
    id: HexId,
    start: f32,
    (i, pitch): (usize, u8),
    at: f32,
    step: f32,
    velocity: Option<f32>,
) -> Result<Option<usize>> {
    let beat = start + at;
    let mut all = rack_patterns(p);
    let r = find(&all, id)?;
    ensure!(
        (-NEAR..all[r].length).contains(&at),
        "Choose a step inside the pattern"
    );
    let ours = part_at(p, &all[r], start, i)?;
    let t = &p.tracks[i];
    if ours.is_none() {
        if velocity.is_none() {
            return Ok(None);
        }
        ensure!(plays(t), "Steps need an instrument or drum track");
        let r = &mut all[r];
        ensure!(
            t.fits(start, r.length, None),
            "{} has no room for {} here",
            t.name,
            r.name
        );
        let mut places = vec![start];
        let mut c = match r.link(t) {
            // Its copy here was removed.
            Some(link) => r.source(p, link).unwrap_or_else(|| {
                let mut c = Clip::new(&r.name, 0., r.length);
                c.link = Some(link);
                c
            }),
            None => {
                places = r.places(p);
                if !places.iter().any(|at| (at - start).abs() < NEAR) {
                    places.push(start);
                }
                let mut c = Clip::new(&r.name, 0., r.length);
                let (track, link) = (t.id.into(), HexId::new());
                c.link = Some(link);
                r.parts.push(Part { track, link });
                c
            }
        };
        c.muted = false;
        for &place in &places {
            if p.tracks[i].fits(place, r.length, None) {
                (c.id, c.start, c.group) = (ObjectId::new(), place, None);
                p.tracks[i].clips.push(c.clone());
                tie(p, r, place);
            }
        }
        p.patterns.retain(|x| x.link != c.link);
        keep(p, &all)?;
    }
    let ours = part_at(p, &all[r], start, i)?;
    ensure!(
        ours.is_some() && rack::holder(&p.tracks[i], beat).map(|x| x.0) == ours,
        "{} has another clip in the way",
        p.tracks[i].name
    );
    let done = set_rack_step(p, (i, pitch), beat, step, velocity)?;
    if let Some(j) = done {
        share(p, (i, j));
    }
    Ok(done)
}

/// Puts a copy at `beat`, or at the next bar where every part has room.
pub fn place_rack_pattern(p: &mut Project, id: HexId, beat: f32) -> Result<f32> {
    let all = rack_patterns(p);
    let r = &all[find(&all, id)?];
    let mut parts = vec![];
    for (i, t) in p.tracks.iter().enumerate() {
        if let Some(c) = r.link(t).and_then(|link| r.source(p, link)) {
            ensure!(t.frozen.is_none(), "Unfreeze {} first", t.name);
            ensure!(plays(t), "{} can't play notes", t.name);
            parts.push((i, c));
        }
    }
    ensure!(!parts.is_empty(), "Add a step to {} first", r.name);
    let fits = |start: f32| {
        parts
            .iter()
            .all(|(i, c)| p.tracks[*i].fits(start, c.length, None))
    };
    let bar = p.meter.bar_at(beat);
    let start = std::iter::once(beat)
        .chain((bar + 1..=p.meter.bar_before(MAX_BEATS)).map(|b| p.meter.bar_start(b)))
        .find(|&start| fits(start))
        .context("No room for this pattern")?;
    for (i, mut c) in parts {
        (c.id, c.start, c.group, c.muted) = (ObjectId::new(), start, None, false);
        p.patterns.retain(|x| x.link != c.link);
        p.tracks[i].clips.push(c);
    }
    tie(p, r, start);
    p.validate()?;
    Ok(start)
}
/// The beat after the copies that follow each other from `start` on.
pub fn after_rack_pattern(p: &Project, r: &RackPattern, start: f32) -> f32 {
    let mut end = start + r.length;
    for place in r.places(p) {
        if (place - end).abs() < NEAR {
            end = place + r.length;
        }
    }
    end
}

/// Turns the copy at `start` into a pattern of its own, to be changed without
/// changing the others.
pub fn vary_rack_pattern(p: &mut Project, id: HexId, start: f32) -> Result<HexId> {
    let mut all = rack_patterns(p);
    let old = all[find(&all, id)?].clone();
    let ids = old.clips_at(p, start);
    ensure!(!ids.is_empty(), "Add a step to {} first", old.name);
    let stem = old.name.trim_end_matches(|c: char| c.is_ascii_digit());
    let name = match stem.strip_suffix(' ').filter(|s| !s.is_empty()) {
        Some(stem) if stem.len() + 1 < old.name.len() => unused_name(p, &all, stem, 2),
        _ => unused_name(p, &all, &old.name, 2),
    };
    let mut parts = vec![];
    for (i, j) in ids {
        let link = HexId::new();
        let track = p.tracks[i].id.into();
        let c = &mut p.tracks[i].clips[j];
        (c.link, c.name) = (Some(link), name.clone());
        parts.push(Part { track, link });
    }
    let r = RackPattern {
        id: HexId::new(),
        name,
        length: old.length,
        parts,
    };
    let id = r.id;
    all.push(r);
    keep(p, &all)?;
    p.validate()?;
    Ok(id)
}

/// Makes a pattern of what already plays between two beats. Clips that reach
/// past them are split there. A part is one clip, muted or not, so a track with
/// both kinds of clips is refused instead of losing the muted ones.
pub fn rack_pattern_from(p: &mut Project, from: f32, to: f32) -> Result<HexId> {
    let mut all = rack_patterns(p);
    let length = to - from;
    let known = |r: &RackPattern| {
        (r.length - length).abs() < NEAR && r.places(p).iter().any(|s| (s - from).abs() < NEAR)
    };
    if let Some(r) = all.iter().find(|r| known(r)) {
        anyhow::bail!("These bars are {} already", r.name);
    }
    let over = |c: &Clip| c.start < to - NEAR && c.end() > from + NEAR;
    let name = unused_name(p, &all, "Pattern", 1);
    let mut parts = vec![];
    for i in 0..p.tracks.len() {
        if !plays(&p.tracks[i]) {
            continue;
        }
        let ids: Vec<_> = (0..p.tracks[i].clips.len())
            .filter(|&j| over(&p.tracks[i].clips[j]))
            .map(|j| (i, j))
            .collect();
        for cut in [from, to] {
            let across: Vec<_> = (0..p.tracks[i].clips.len())
                .filter(|&j| {
                    let c = &p.tracks[i].clips[j];
                    c.start < cut - NEAR && c.end() > cut + NEAR
                })
                .map(|j| (i, j))
                .collect();
            if !across.is_empty() {
                split_clips(p, &across, false, &[cut])?;
            }
        }
        if ids.is_empty() {
            continue;
        }
        let t = &mut p.tracks[i];
        let mut inside: Vec<Clip> = t.clips.iter().filter(|c| over(c)).cloned().collect();
        inside.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut c = Clip::new(&name, from, length);
        let full = |c: &&Clip| !c.notes.is_empty() || !c.controls.is_empty();
        c.muted = inside.iter().filter(full).all(|c| c.muted);
        ensure!(
            c.muted || !inside.iter().filter(full).any(|c| c.muted),
            "{} has muted clips next to others in these bars. Unmute or delete them first",
            t.name
        );
        for (index, old) in inside.iter().enumerate() {
            let by = old.start - from;
            for n in &old.notes {
                let mut n = *n;
                // A clip cuts its notes off where it ends.
                n.duration = n.duration.min(old.length - n.start).max(MIN_NOTE_BEATS);
                n.start += by;
                c.notes.push(n);
            }
            // Control lanes originally ended at the clip boundary. Keep the
            // last glide endpoint just before the reset, never glide across it.
            let end = (old.end() - from).min(length);
            let reset = end < length && !old.controls.is_empty();
            let mut last = HashMap::new();
            for x in &old.controls {
                let mut x = *x;
                x.beat += by;
                if reset {
                    x.beat = x.beat.min(end.next_down().max(0.));
                    last.insert(x.control, c.controls.len());
                }
                c.controls.push(x);
            }
            let next = inside.get(index + 1).filter(|clip| clip.start == old.end());
            let mut lanes: Vec<_> = last.into_iter().collect();
            lanes.sort_by_key(|&(_, i)| i);
            for (control, i) in lanes {
                c.controls[i].glide = false;
                if next.is_some_and(|clip| {
                    clip.controls
                        .iter()
                        .any(|p| p.control == control && p.beat == 0.)
                }) {
                    continue;
                }
                let value = match control {
                    Control::Expression | Control::Cc(7 | 11) => 1.,
                    _ => 0.,
                };
                c.controls.push(ControlPoint {
                    control,
                    beat: end,
                    value,
                    glide: false,
                });
            }
        }
        if c.notes.is_empty() {
            // An empty clip would be in the way of a part drawn here later.
            if !inside.iter().any(|x| full(&x)) {
                t.clips.retain(|c| !over(c));
            }
            continue;
        }
        let link = HexId::new();
        c.link = Some(link);
        parts.push(Part {
            track: t.id.into(),
            link,
        });
        t.clips.retain(|c| !over(c));
        t.clips.push(c);
    }
    ensure!(!parts.is_empty(), "There are no notes in these bars");
    let r = RackPattern {
        id: HexId::new(),
        name,
        length,
        parts,
    };
    tie(p, &r, from);
    let id = r.id;
    all.push(r);
    keep(p, &all)?;
    p.validate()?;
    Ok(id)
}

/// A longer pattern repeats what it plays. A shorter one keeps the beginning.
pub fn resize_rack_pattern(p: &mut Project, id: HexId, length: f32) -> Result<()> {
    let mut all = rack_patterns(p);
    let at = find(&all, id)?;
    let r = &mut all[at];
    let old = r.length;
    ensure!(
        (MIN_NOTE_BEATS..=MAX_BEATS).contains(&length),
        "Choose another length"
    );
    let change = |c: &mut Clip| {
        let times = (length / old).ceil().max(1.) as usize;
        let (notes, controls) = (c.notes.to_vec(), c.controls.to_vec());
        c.notes.clear();
        c.controls.clear();
        for k in 0..times {
            let by = k as f32 * old;
            for n in &notes {
                let mut n = *n;
                // It was cut off at the old end, so it is in every repeat.
                n.duration = n.duration.min(old - n.start);
                n.start += by;
                if n.start < length - NEAR {
                    n.duration = n.duration.min(length - n.start).max(MIN_NOTE_BEATS);
                    c.notes.push(n);
                }
            }
            for x in controls.iter().filter(|x| x.beat <= old) {
                let mut x = *x;
                x.beat += by;
                if x.beat <= length {
                    c.controls.push(x);
                }
            }
        }
        c.length = length;
    };
    let ids: Vec<_> = r.clips(p).map(|(id, _)| id).collect();
    for &(i, j) in &ids {
        let (t, c) = (&p.tracks[i], &p.tracks[i].clips[j]);
        ensure!(t.frozen.is_none(), "Unfreeze {} first", t.name);
        ensure!(
            t.fits(c.start, length, Some(j)),
            "{} has no room for a longer pattern at bar {}",
            t.name,
            p.meter.bar_at(c.start)
        );
    }
    for &(i, j) in &ids {
        change(&mut p.tracks[i].clips[j]);
    }
    let ours = |c: &Clip| c.link.is_some_and(|l| r.parts.iter().any(|x| x.link == l));
    for c in p.patterns.iter_mut().filter(|c| ours(c)) {
        change(c);
    }
    r.length = length;
    keep(p, &all)?;
    p.validate()
}

/// Names the pattern and all of its clips.
pub fn rename_rack_pattern(p: &mut Project, id: HexId, name: &str) -> Result<()> {
    let name = name.trim();
    ensure!(!name.is_empty() && name.len() <= 256, "Name the pattern");
    let mut all = rack_patterns(p);
    let at = find(&all, id)?;
    let r = &mut all[at];
    r.name = name.into();
    for part in r.parts.clone() {
        rename_pattern(p, PatternKey::Link(part.link), name)?;
    }
    keep(p, &all)
}
/// Fills or clears a row of the pattern, as `fill_rack_row` does for bars.
pub fn fill_pattern_row(
    p: &mut Project,
    id: HexId,
    start: f32,
    row: (usize, u8),
    step: f32,
    every: usize,
    velocity: f32,
) -> Result<String> {
    // Gives the track a part if it has none, and stops at any other clip.
    let first = (every > 0).then_some(velocity);
    set_pattern_step(p, id, start, row, 0., step, first)?;
    let all = rack_patterns(p);
    let r = &all[find(&all, id)?];
    let Some(j) = part_at(p, r, start, row.0)? else {
        return Ok("Cleared the row".into());
    };
    let label = fill_rack_row(p, row, start..start + r.length, step, every, velocity)?;
    share(p, (row.0, j));
    Ok(label)
}
/// Forgets the pattern and removes its copies from the song.
pub fn delete_rack_pattern(p: &mut Project, id: HexId) -> Result<()> {
    let mut all = rack_patterns(p);
    let r = all.remove(find(&all, id)?);
    for t in p.tracks.iter_mut() {
        if t.clips.iter().any(|c| r.owns(t, c)) {
            ensure!(t.frozen.is_none(), "Unfreeze {} first", t.name);
            let track = HexId::from(t.id);
            t.clips.retain(|c| {
                c.link
                    .is_none_or(|link| !r.parts.contains(&Part { track, link }))
            });
        }
    }
    p.patterns
        .retain(|c| c.link.is_none_or(|l| r.parts.iter().all(|x| x.link != l)));
    keep(p, &all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Project {
        Project {
            tracks: vec![
                Track::new("Kit", Sound::Drums),
                Track::new("Bass", Sound::Bass),
                Track::new("Voice", Sound::Audio),
            ],
            ..Default::default()
        }
    }
    fn hits(p: &Project, track: usize) -> Vec<(f32, usize)> {
        let clips = p.tracks[track].clips.iter();
        let mut all: Vec<_> = clips.map(|c| (c.start, c.notes.len())).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }

    #[test]
    fn a_pattern_holds_every_track_and_its_copies_change_together() -> Result<()> {
        let mut p = song();
        let (id, start) = new_rack_pattern(&mut p, 5., 1)?;
        assert_eq!(start, 4.);
        assert!(place_rack_pattern(&mut p, id, 8.).is_err(), "nothing in it");
        set_pattern_step(&mut p, id, start, (0, 36), 0., 0.25, Some(0.9))?;
        assert_eq!(place_rack_pattern(&mut p, id, 8.)?, 8.);
        // A track that joins later joins everywhere.
        set_pattern_step(&mut p, id, 8., (1, 40), 1., 0.25, Some(0.7))?;
        set_pattern_step(&mut p, id, 4., (0, 38), 1., 0.25, Some(0.9))?;
        assert_eq!(hits(&p, 0), [(4., 2), (8., 2)]);
        assert_eq!(hits(&p, 1), [(4., 1), (8., 1)]);
        let r = &rack_patterns(&p)[0];
        assert_eq!((r.name.as_str(), r.places(&p)), ("Pattern 1", vec![4., 8.]));
        let group = |start: f32| {
            let of = |i: usize| p.tracks[i].clips.iter().find(|c| c.start == start);
            (of(0).unwrap().group, of(1).unwrap().group)
        };
        assert!(group(4.).0.is_some() && group(4.).0 == group(4.).1);
        assert_ne!(group(4.).0, group(8.).0);
        assert_eq!(after_rack_pattern(&p, r, 4.), 12.);
        assert!(set_pattern_step(&mut p, id, 4., (2, 60), 0., 0.25, Some(1.)).is_err());
        // Clearing a step reaches every copy too.
        set_pattern_step(&mut p, id, 8., (0, 38), 1., 0.25, None)?;
        assert_eq!(hits(&p, 0), [(4., 1), (8., 1)]);
        p.validate()
    }

    #[test]
    fn a_variation_leaves_the_original_alone() -> Result<()> {
        let mut p = song();
        let (id, _) = new_rack_pattern(&mut p, 0., 1)?;
        for (row, at) in [((0, 36), 0.), ((1, 40), 2.)] {
            set_pattern_step(&mut p, id, 0., row, at, 0.25, Some(0.9))?;
        }
        place_rack_pattern(&mut p, id, 4.)?;
        let other = vary_rack_pattern(&mut p, id, 4.)?;
        set_pattern_step(&mut p, other, 4., (0, 38), 1., 0.25, Some(0.9))?;
        assert_eq!(hits(&p, 0), [(0., 1), (4., 2)]);
        let all = rack_patterns(&p);
        assert_eq!(all[1].name, "Pattern 2");
        assert_eq!((all[0].places(&p), all[1].places(&p)), (vec![0.], vec![4.]));
        rename_rack_pattern(&mut p, other, "Fill")?;
        assert_eq!(p.tracks[1].clips[1].name, "Fill");
        let third = vary_rack_pattern(&mut p, other, 4.)?;
        assert_eq!(rack_patterns(&p)[2].name, "Fill 2");
        delete_rack_pattern(&mut p, third)?;
        assert_eq!(hits(&p, 0), [(0., 1)]);
        assert_eq!(hits(&p, 1), [(0., 1)]);
        Ok(())
    }

    #[test]
    fn bars_that_already_play_become_a_pattern_without_a_change_in_sound() -> Result<()> {
        let mut p = song();
        let mut long = Clip::new("Groove", 0., 12.);
        for beat in 0..12 {
            long.add(36, beat as f32, 0.25, 0.5 + beat as f32 / 100.);
        }
        p.tracks[0].clips.push(long);
        let mut c = Clip::new("Line", 5., 2.);
        c.add(40, 0.5, 1., 0.8);
        p.tracks[1].clips.push(c);
        let heard = |p: &Project| {
            let mut all: Vec<_> = (p.tracks.iter().enumerate())
                .flat_map(|(i, t)| t.clips.iter().map(move |c| (i, c)))
                .flat_map(|(i, c)| {
                    c.notes
                        .iter()
                        .map(move |n| (i, c.start + n.start, n.velocity))
                })
                .map(|(i, at, v)| (i, (at * 1000.) as i32, (v * 1000.).round() as i32))
                .collect();
            all.sort_unstable();
            all
        };
        let before = heard(&p);
        let id = rack_pattern_from(&mut p, 4., 8.)?;
        assert_eq!(heard(&p), before);
        assert_eq!(hits(&p, 0), [(0., 4), (4., 4), (8., 4)]);
        assert_eq!(hits(&p, 1), [(4., 1)]);
        assert!(
            rack_pattern_from(&mut p, 4., 8.).is_err(),
            "it is one already"
        );
        // The kit is in the way at bar 3, so the copy goes after it.
        assert_eq!(place_rack_pattern(&mut p, id, 8.)?, 12.);
        Ok(())
    }

    #[test]
    fn a_longer_pattern_repeats_and_needs_room_everywhere() -> Result<()> {
        let mut p = song();
        let (id, _) = new_rack_pattern(&mut p, 0., 1)?;
        set_pattern_step(&mut p, id, 0., (0, 36), 3., 0.25, Some(0.9))?;
        place_rack_pattern(&mut p, id, 8.)?;
        resize_rack_pattern(&mut p, id, 8.)?;
        assert_eq!(hits(&p, 0), [(0., 2), (8., 2)]);
        let mut full = p.clone();
        let error = resize_rack_pattern(&mut full, id, 16.).unwrap_err();
        assert!(error.to_string().contains("no room"), "{error}");
        resize_rack_pattern(&mut p, id, 4.)?;
        assert_eq!(hits(&p, 0), [(0., 1), (8., 1)]);
        Ok(())
    }

    #[test]
    fn a_pattern_outlives_its_copies_and_a_saved_file() -> Result<()> {
        let mut p = song();
        let (id, _) = new_rack_pattern(&mut p, 0., 1)?;
        set_pattern_step(&mut p, id, 0., (0, 36), 0., 0.25, Some(0.9))?;
        let before = p.clone();
        p.tracks[0].clips.clear();
        sync_links(&before, &mut p);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("song.vibe");
        crate::files::save(&p, &path)?;
        let mut p = crate::files::load(&path)?.0;
        assert!(rack_patterns(&p)[0].places(&p).is_empty());
        assert_eq!(place_rack_pattern(&mut p, id, 4.)?, 4.);
        assert_eq!(hits(&p, 0), [(4., 1)]);
        assert!(p.patterns.is_empty());
        Ok(())
    }

    #[test]
    fn a_deleted_pattern_leaves_nothing_behind_but_an_unlinked_one_can_be_used_again() -> Result<()>
    {
        let mut p = song();
        let (id, _) = new_rack_pattern(&mut p, 0., 1)?;
        set_pattern_step(&mut p, id, 0., (0, 36), 0., 0.25, Some(0.9))?;
        let made = p.clone();
        delete_rack_pattern(&mut p, id)?;
        sync_links(&made, &mut p);
        assert!(p.patterns.is_empty() && p.tracks[0].clips.is_empty());
        // The clip stays in the song, and so does what the pattern plays.
        let mut p = made.clone();
        make_unique(&mut p, &[(0, 0)])?;
        sync_links(&made, &mut p);
        assert_eq!(place_rack_pattern(&mut p, id, 0.)?, 4.);
        assert_eq!(hits(&p, 0), [(0., 1), (4., 1)]);
        // So does changing the only copy.
        let mut p = made.clone();
        vary_rack_pattern(&mut p, id, 0.)?;
        sync_links(&made, &mut p);
        assert_eq!(place_rack_pattern(&mut p, id, 4.)?, 4.);
        p.validate()
    }

    #[test]
    fn bars_with_an_empty_clip_and_a_ringing_note_make_a_clean_pattern() -> Result<()> {
        let mut p = song();
        let mut c = Clip::new("Hit", 0., 1.);
        c.add(36, 0.5, 3., 0.8);
        p.tracks[0].clips.push(c);
        p.tracks[1].clips.push(Clip::new("Empty", 0., 4.));
        let id = rack_pattern_from(&mut p, 0., 4.)?;
        assert_eq!(p.tracks[0].clips[0].notes[0].duration, 0.5);
        assert!(p.tracks[1].clips.is_empty());
        place_rack_pattern(&mut p, id, 4.)?;
        set_pattern_step(&mut p, id, 0., (1, 40), 1., 0.25, Some(0.7))?;
        assert_eq!(hits(&p, 1), [(0., 1), (4., 1)]);
        Ok(())
    }

    #[test]
    fn a_frozen_part_is_never_left_out_of_a_copy() -> Result<()> {
        let mut p = song();
        let (id, _) = new_rack_pattern(&mut p, 0., 1)?;
        for row in [(0, 36), (1, 40)] {
            set_pattern_step(&mut p, id, 0., row, 0., 0.25, Some(0.9))?;
        }
        p.tracks[1].frozen = Some(crate::model::Frozen::single(0));
        let error = place_rack_pattern(&mut p, id, 4.).unwrap_err();
        assert!(error.to_string().contains("Unfreeze Bass"), "{error}");
        assert!(resize_rack_pattern(&mut p, id, 8.).is_err());
        assert_eq!(hits(&p, 0), [(0., 1)]);
        assert_eq!(hits(&p, 1), [(0., 1)]);
        assert!(set_pattern_step(&mut p, id, 0., (1, 40), 1., 0.25, Some(0.9)).is_err());
        assert_eq!(hits(&p, 1), [(0., 1)]);
        Ok(())
    }

    #[test]
    fn joined_clips_reset_pitch_without_extending_a_glide() -> Result<()> {
        let mut p = song();
        for start in [0., 2.] {
            let mut c = Clip::new("Part", start, 2.);
            c.add(60, 0., 1., 0.8);
            if start == 0. {
                for (beat, value) in [(0., 0.), (2., 2.)] {
                    c.controls.push(ControlPoint {
                        control: Control::PitchBend,
                        beat,
                        value,
                        glide: true,
                    });
                }
            }
            p.tracks[1].clips.push(c);
        }
        rack_pattern_from(&mut p, 0., 4.)?;
        let points = &p.tracks[1].clips[0].controls;
        assert_eq!(points.len(), 3);
        assert!(points[0].glide && !points[1].glide);
        assert!(points[1].beat < 2. && points[1].value == 2.);
        assert_eq!((points[2].beat, points[2].value), (2., 0.));
        Ok(())
    }

    #[test]
    fn muted_clips_are_never_dropped_when_bars_become_a_pattern() -> Result<()> {
        let mut p = song();
        for (start, muted) in [(0., true), (2., false)] {
            let mut c = Clip::new("Take", start, 2.);
            c.add(36, 0., 1., 0.8);
            c.muted = muted;
            p.tracks[0].clips.push(c);
        }
        let mut q = p.clone();
        let error = rack_pattern_from(&mut q, 0., 4.).unwrap_err().to_string();
        assert!(error.contains("Kit has muted clips"), "{error}");
        // A muted clip that only bends or moves a control counts as well.
        let mut q = p.clone();
        let c = &mut q.tracks[0].clips[0];
        c.notes.clear();
        c.controls.push(ControlPoint {
            beat: 0.,
            control: Control::Cc(1),
            value: 0.5,
            glide: false,
        });
        assert!(rack_pattern_from(&mut q, 0., 4.).is_err());
        // An empty one has nothing to lose.
        let mut q = p.clone();
        q.tracks[0].clips[0].notes.clear();
        rack_pattern_from(&mut q, 0., 4.)?;
        assert_eq!(hits(&q, 0), [(0., 1)]);
        assert!(!q.tracks[0].clips[0].muted);
        // The part is muted when the only clip with notes is.
        let mut q = p.clone();
        q.tracks[0].clips[1].notes.clear();
        rack_pattern_from(&mut q, 0., 4.)?;
        assert_eq!(hits(&q, 0), [(0., 1)]);
        assert!(q.tracks[0].clips[0].muted);
        // All muted stays muted, with every note.
        p.tracks[0].clips[1].muted = true;
        rack_pattern_from(&mut p, 0., 4.)?;
        assert_eq!(hits(&p, 0), [(0., 2)]);
        assert!(p.tracks[0].clips[0].muted);
        p.validate()
    }

    #[test]
    fn a_clip_of_its_own_under_a_copy_is_never_edited() -> Result<()> {
        let mut p = song();
        let (id, _) = new_rack_pattern(&mut p, 0., 1)?;
        set_pattern_step(&mut p, id, 0., (0, 36), 0., 0.25, Some(0.9))?;
        for (start, length) in [(0., 4.), (10., 1.)] {
            let mut c = Clip::new("Line", start, length);
            c.add(40, 0., 1., 0.8);
            p.tracks[1].clips.push(c);
        }
        place_rack_pattern(&mut p, id, 8.)?;
        for (start, at) in [(0., 0.), (0., 2.), (8., 0.), (8., 2.)] {
            for velocity in [Some(0.5), None] {
                let mut q = p.clone();
                let done = set_pattern_step(&mut q, id, start, (1, 40), at, 0.25, velocity);
                let error = done.unwrap_err().to_string();
                assert!(error.contains("not part of Pattern 1"), "{error}");
                assert_eq!(q, p);
            }
            for every in [0, 1] {
                let mut q = p.clone();
                assert!(fill_pattern_row(&mut q, id, start, (1, 40), 0.25, every, 0.5).is_err());
                assert_eq!(q, p);
            }
        }
        // A step past the end would land in the next clip.
        assert!(set_pattern_step(&mut p, id, 0., (0, 36), 4., 0.25, Some(1.)).is_err());
        // The pattern's own rows still work, and clearing a free track is fine.
        fill_pattern_row(&mut p, id, 8., (0, 42), 0.5, 2, 0.5)?;
        assert_eq!(hits(&p, 0), [(0., 5), (8., 5)]);
        p.tracks[1].clips.clear();
        fill_pattern_row(&mut p, id, 0., (1, 40), 0.5, 0, 0.5)?;
        assert!(p.tracks[1].clips.is_empty());
        fill_pattern_row(&mut p, id, 0., (1, 40), 0.5, 2, 0.5)?;
        assert_eq!(hits(&p, 1), [(0., 4), (8., 4)]);
        p.validate()
    }

    #[test]
    fn a_part_resized_by_hand_leaves_the_pattern_as_it_was() -> Result<()> {
        let mut p = song();
        let (id, _) = new_rack_pattern(&mut p, 0., 1)?;
        for row in [(0, 36), (1, 40)] {
            set_pattern_step(&mut p, id, 0., row, 3., 0.25, Some(0.9))?;
        }
        place_rack_pattern(&mut p, id, 8.)?;
        let made = p.clone();
        for length in [2., 6.] {
            let mut p = made.clone();
            let c = &mut p.tracks[0].clips[0];
            c.length = length;
            c.notes.retain(|n| n.start < length);
            let own = c.notes.len();
            sync_links(&made, &mut p);
            let clips = &p.tracks[0].clips;
            assert_eq!((clips[0].link, clips[0].length), (None, length));
            assert_eq!(clips[0].notes.len(), own);
            assert_eq!(clips[1], made.tracks[0].clips[1]);
            assert_eq!(p.tracks[1], made.tracks[1]);
            // It is a clip of its own now, so the pattern leaves it alone.
            assert!(set_pattern_step(&mut p, id, 0., (0, 36), 0., 0.25, Some(1.)).is_err());
            set_pattern_step(&mut p, id, 8., (0, 36), 0., 0.25, Some(1.))?;
            assert_eq!(hits(&p, 0), [(0., own), (8., 2)]);
            p.validate()?;
        }
        // The edges in the arrangement do the same.
        let mut p = made.clone();
        resize_clips(&mut p, &[(0, 0)], false, false, 2.)?;
        sync_links(&made, &mut p);
        assert_eq!(p.tracks[0].clips[0].link, None);
        assert_eq!(p.tracks[0].clips[1], made.tracks[0].clips[1]);
        // The pattern's own length reaches every copy.
        let mut p = made.clone();
        resize_rack_pattern(&mut p, id, 8.)?;
        let resized = p.clone();
        sync_links(&made, &mut p);
        assert_eq!(p, resized);
        Ok(())
    }
}
