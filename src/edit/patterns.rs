//! Phrases to use again. Every clip of notes is one, and clips that sound the
//! same or share a link are one together. A linked phrase outlives its last
//! copy: `Project::patterns` keeps it until it is deleted there.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

pub const MAX_PATTERNS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PatternKey {
    Link(HexId),
    /// An unlinked clip, by its own identity.
    Clip(u64),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub key: PatternKey,
    pub name: String,
    /// Copies in the arrangement, the first of them, and its track.
    pub uses: usize,
    pub first: Option<ClipId>,
    pub track: String,
}

fn content(c: &Clip) -> u64 {
    let mut h = DefaultHasher::new();
    (c.length.to_bits(), c.notes.len(), c.controls.len()).hash(&mut h);
    for n in &c.notes {
        (n.pitch, n.start.to_bits(), n.duration.to_bits()).hash(&mut h);
        n.velocity.to_bits().hash(&mut h);
    }
    h.finish()
}
fn same(a: &Clip, b: &Clip) -> bool {
    (a.length, &a.notes, &a.controls) == (b.length, &b.notes, &b.controls)
}

/// Every phrase in the song in order of appearance, then the ones put aside.
pub fn patterns(p: &Project) -> Vec<Pattern> {
    let mut all: Vec<Pattern> = vec![];
    let mut links = HashMap::new();
    let mut alike: HashMap<(usize, u64), Vec<(ClipId, usize)>> = HashMap::new();
    for (i, t) in p.tracks.iter().enumerate() {
        let mut order: Vec<_> = (0..t.clips.len()).collect();
        order.sort_by(|&a, &b| t.clips[a].start.total_cmp(&t.clips[b].start));
        for j in order {
            let c = &t.clips[j];
            if c.sample.is_some() || c.notes.is_empty() && c.link.is_none() {
                continue;
            }
            let known = match c.link {
                Some(link) => links.get(&link).copied(),
                None => alike.get(&(i, content(c))).and_then(|list| {
                    let found = list
                        .iter()
                        .find(|((a, b), _)| same(&p.tracks[*a].clips[*b], c));
                    found.map(|f| f.1)
                }),
            };
            if let Some(at) = known {
                all[at].uses += 1;
                continue;
            }
            match c.link {
                Some(link) => _ = links.insert(link, all.len()),
                None => alike
                    .entry((i, content(c)))
                    .or_default()
                    .push(((i, j), all.len())),
            }
            all.push(Pattern {
                key: c.link.map_or(PatternKey::Clip(c.id.0), PatternKey::Link),
                name: c.name.clone(),
                uses: 1,
                first: Some((i, j)),
                track: t.name.clone(),
            });
        }
    }
    for c in &p.patterns {
        if let Some(link) = c.link
            && !links.contains_key(&link)
        {
            all.push(Pattern {
                key: PatternKey::Link(link),
                name: c.name.clone(),
                uses: 0,
                first: None,
                track: String::new(),
            });
        }
    }
    all
}

fn find(p: &Project, key: PatternKey) -> Option<ClipId> {
    p.tracks.iter().enumerate().find_map(|(i, t)| {
        let j = t.clips.iter().position(|c| match key {
            PatternKey::Link(link) => c.link == Some(link),
            PatternKey::Clip(id) => c.id.0 == id,
        })?;
        Some((i, j))
    })
}

/// Puts another copy in the song. Copies share a link, so an edit to one is an
/// edit to all. Without a track it joins the one it came from, or else
/// `fallback`. Without room at `beat` it takes the next free bar.
pub fn place_pattern(
    p: &mut Project,
    key: PatternKey,
    track: Option<usize>,
    fallback: usize,
    beat: f32,
) -> Result<ClipId> {
    let at = find(p, key);
    let mut c = match (at, key) {
        (Some((i, j)), _) => {
            let c = &mut p.tracks[i].clips[j];
            c.link.get_or_insert_with(HexId::new);
            c.clone()
        }
        (None, PatternKey::Link(link)) => {
            let kept = p.patterns.iter().find(|c| c.link == Some(link));
            kept.context("This pattern is gone")?.clone()
        }
        _ => anyhow::bail!("This pattern is gone"),
    };
    let plays = |p: &Project, i: &usize| {
        p.tracks
            .get(*i)
            .is_some_and(|t| t.sound != Sound::Audio && !t.bus && t.frozen.is_none())
    };
    let i = match track {
        Some(i) => Some(i).filter(|i| plays(p, i)),
        None => at
            .map(|a| a.0)
            .into_iter()
            .chain([fallback])
            .find(|i| plays(p, i)),
    };
    let i = i.context("Patterns go on a track that plays notes")?;
    let start = if p.tracks[i].fits(beat, c.length, None) {
        beat
    } else {
        ensure!(track.is_none(), "No room for this pattern there");
        let bar = p.meter.bar_at(beat);
        (bar + 1..=p.meter.bar_before(MAX_BEATS))
            .map(|b| p.meter.bar_start(b))
            .find(|&b| p.tracks[i].fits(b, c.length, None))
            .context("No room for this pattern")?
    };
    c.id = ObjectId::new();
    c.start = start;
    c.muted = false;
    c.group = None;
    p.tracks[i].clips.push(c);
    p.patterns
        .retain(|c| c.link.is_none_or(|l| key != PatternKey::Link(l)));
    p.validate()?;
    Ok((i, p.tracks[i].clips.len() - 1))
}
/// Puts an empty pattern a bar long on a track, to be filled in there.
pub fn new_pattern(p: &mut Project, track: usize, beat: f32) -> Result<ClipId> {
    let bar = p.meter.bar_at(beat).min(p.meter.bar_before(MAX_BEATS));
    let start = p.meter.bar_start(bar);
    let names: HashSet<_> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .chain(&p.patterns)
        .map(|c| c.name.as_str())
        .collect();
    let name = (1..)
        .map(|n| format!("Pattern {n}"))
        .find(|n| !names.contains(n.as_str()))
        .unwrap();
    let mut c = Clip::new(&name, start, p.meter.bar_end(bar) - start);
    let link = HexId::new();
    c.link = Some(link);
    p.patterns.push(c);
    place_pattern(p, PatternKey::Link(link), None, track, start)
}
/// Names every copy.
pub fn rename_pattern(p: &mut Project, key: PatternKey, name: &str) -> Result<()> {
    let name = name.trim();
    ensure!(!name.is_empty() && name.len() <= 256, "Name the pattern");
    let source = find(p, key).map(|(i, j)| (i, p.tracks[i].clips[j].clone()));
    for (i, t) in p.tracks.iter_mut().enumerate() {
        for c in &mut t.clips {
            let ours = match (key, &source) {
                (PatternKey::Link(link), _) => c.link == Some(link),
                (_, Some((at, s))) => {
                    *at == i && c.link.is_none() && c.sample.is_none() && same(c, s)
                }
                _ => false,
            };
            if ours {
                c.name = name.into();
            }
        }
    }
    for c in &mut p.patterns {
        if c.link.is_some_and(|l| key == PatternKey::Link(l)) {
            c.name = name.into();
        }
    }
    Ok(())
}
/// Forgets a pattern that is not in the arrangement.
pub fn forget_pattern(p: &mut Project, key: PatternKey) {
    p.patterns
        .retain(|c| c.link.is_none_or(|l| key != PatternKey::Link(l)));
}

/// Puts aside linked phrases whose last copy an edit removed. Beyond the limit
/// the oldest one goes, but never one that a rack pattern still plays. When only
/// those are left the song is over the limit, and `Project::validate` refuses
/// the edit.
pub(super) fn keep(before: &Project, after: &mut Project) {
    let clips = |p: &Project| {
        p.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| (c.id.0, c.link))
            .collect::<Vec<_>>()
    };
    let now = clips(after);
    let there: HashSet<_> = now.iter().map(|c| c.0).collect();
    let linked: HashSet<_> = now.iter().filter_map(|c| c.1).collect();
    // A copy that came back, by undoing by hand or a paste, needs no keeping.
    if after
        .patterns
        .iter()
        .any(|c| c.link.is_some_and(|l| linked.contains(&l)))
    {
        after
            .patterns
            .retain(|c| c.link.is_none_or(|l| !linked.contains(&l)));
    }
    let mut racks = None;
    let mut lost: Vec<Clip> = vec![];
    let mut alive = HashSet::new();
    for c in before.tracks.iter().flat_map(|t| t.clips.iter()) {
        let Some(link) = c.link.filter(|l| !linked.contains(l)) else {
            continue;
        };
        let (was, is) =
            racks.get_or_insert_with(|| (racks::rack_links(before), racks::rack_links(after)));
        if was.contains(&link) && !is.contains(&link) {
            // Its rack pattern was deleted.
            continue;
        }
        // Unlinked, not removed. A rack pattern still needs what it played.
        if there.contains(&c.id.0) && !is.contains(&link) {
            alive.insert(link);
        } else if c.sample.is_none() && lost.iter().all(|x| x.link != Some(link)) {
            lost.push(c.clone());
        }
    }
    if lost.is_empty() {
        return;
    }
    for mut c in lost {
        let known = after.patterns.iter().any(|x| x.link == c.link);
        if known || c.link.is_some_and(|l| alive.contains(&l)) {
            continue;
        }
        c.start = 0.;
        c.group = None;
        after.patterns.push(c);
    }
    let (_, needed) = racks.unwrap_or_default();
    while after.patterns.len() > MAX_PATTERNS {
        let spare = |c: &Clip| c.link.is_none_or(|l| !needed.contains(&l));
        let Some(i) = after.patterns.iter().position(spare) else {
            break;
        };
        after.patterns.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Project {
        let mut p = Project::default();
        let mut t = Track::new("Keys", Sound::Keys);
        for (name, start) in [("A", 0.), ("B", 4.), ("A", 8.)] {
            let mut c = Clip::new(name, start, 4.);
            c.add(if name == "A" { 60 } else { 67 }, 0., 1., 0.8);
            t.clips.push(c);
        }
        p.tracks = vec![t, Track::new("Voice", Sound::Audio)];
        p
    }

    #[test]
    fn patterns_group_copies_and_place_linked_ones() {
        let mut p = song();
        let list = patterns(&p);
        let seen: Vec<_> = list.iter().map(|x| (x.name.as_str(), x.uses)).collect();
        assert_eq!(seen, [("A", 2), ("B", 1)]);
        // The bar is taken, so it goes to the next free one.
        let at = place_pattern(&mut p, list[1].key, None, 0, 0.).unwrap();
        assert_eq!((at.0, p.tracks[0].clips[at.1].start), (0, 12.));
        assert!(place_pattern(&mut p, list[1].key, Some(1), 0, 0.).is_err());
        assert!(place_pattern(&mut p, list[1].key, Some(0), 0, 0.).is_err());
        // An edit to one copy is an edit to all.
        let before = p.clone();
        p.tracks[0].clips[at.1].notes[0].pitch = 72;
        sync_links(&before, &mut p);
        assert_eq!(p.tracks[0].clips[1].notes[0].pitch, 72);
        let list = patterns(&p);
        assert_eq!((list[1].name.as_str(), list[1].uses), ("B", 2));
        rename_pattern(&mut p, list[1].key, "Bridge").unwrap();
        assert!(
            [1, at.1]
                .iter()
                .all(|&j| p.tracks[0].clips[j].name == "Bridge")
        );
    }

    #[test]
    fn a_linked_pattern_outlives_its_copies_but_an_unlinked_clip_does_not() {
        let mut p = song();
        let key = patterns(&p)[1].key;
        place_pattern(&mut p, key, None, 0, 12.).unwrap();
        let before = p.clone();
        p.tracks[0]
            .clips
            .retain(|c| c.link.is_none() && c.start != 8.);
        sync_links(&before, &mut p);
        assert_eq!(p.patterns.len(), 1);
        p.validate().unwrap();
        let kept = patterns(&p).pop().unwrap();
        assert_eq!((kept.name.as_str(), kept.uses), ("B", 0));
        let saved = serde_json::to_vec(&p).unwrap();
        assert_eq!(serde_json::from_slice::<Project>(&saved).unwrap(), p);
        // Back in the song, it is an ordinary linked clip again.
        place_pattern(&mut p, kept.key, None, 0, 20.).unwrap();
        assert!(p.patterns.is_empty());
        // Unlinking the last copy leaves it in the song, so there is nothing to keep.
        let before = p.clone();
        for c in &mut p.tracks[0].clips {
            c.link = None;
        }
        sync_links(&before, &mut p);
        assert!(p.patterns.is_empty());
    }

    /// A kit with a rack pattern whose only copy is in the song, and as many
    /// phrases put aside as fit.
    fn full() -> (Project, HexId) {
        let mut p = Project::default();
        p.tracks.push(Track::new("Kit", Sound::Drums));
        let (id, _) = new_rack_pattern(&mut p, 0., 1).unwrap();
        set_pattern_step(&mut p, id, 0., (0, 36), 0., 0.25, Some(0.9)).unwrap();
        for n in 0..MAX_PATTERNS {
            let mut c = Clip::new(&format!("Old {n}"), 0., 4.);
            c.link = Some(HexId::new());
            p.patterns.push(c);
        }
        p.validate().unwrap();
        (p, id)
    }

    #[test]
    fn the_limit_never_drops_what_a_rack_pattern_plays() {
        let (mut p, id) = full();
        // The rack's phrase becomes the oldest one put aside.
        p.patterns.pop();
        let before = p.clone();
        p.tracks[0].clips.clear();
        sync_links(&before, &mut p);
        assert_eq!(p.patterns.len(), MAX_PATTERNS);
        let kept = p.patterns.pop().unwrap();
        p.patterns.insert(0, kept);
        // More phrases leave the song. The oldest ordinary one goes instead.
        let mut c = Clip::new("Late", 0., 4.);
        c.link = Some(HexId::new());
        p.tracks[0].clips.push(c);
        let before = p.clone();
        p.tracks[0].clips.clear();
        sync_links(&before, &mut p);
        assert_eq!(p.patterns.len(), MAX_PATTERNS);
        assert_eq!(p.patterns[1].name, "Old 1");
        assert_eq!(p.patterns.last().unwrap().name, "Late");
        p.validate().unwrap();
        place_rack_pattern(&mut p, id, 0.).unwrap();
        assert_eq!(p.tracks[0].clips[0].notes.len(), 1);
    }

    #[test]
    fn an_edit_is_refused_when_every_phrase_put_aside_is_needed() {
        let (mut p, id) = full();
        // One more rack pattern plays all of the others.
        let mut all = serde_json::to_value(rack_patterns(&p)).unwrap();
        let mut other = all[0].clone();
        let part = all[0]["parts"][0].clone();
        other["id"] = serde_json::to_value(HexId::new()).unwrap();
        other["parts"] = (p.patterns.iter())
            .map(|c| {
                let mut part = part.clone();
                part["link"] = serde_json::to_value(c.link).unwrap();
                part
            })
            .collect();
        all.as_array_mut().unwrap().push(other);
        let map = std::sync::Arc::make_mut(p.extensions.as_mut().unwrap());
        *map.values_mut().next().unwrap() = all;
        assert_eq!(rack_patterns(&p).len(), 2);
        let before = p.clone();
        p.tracks[0].clips.clear();
        sync_links(&before, &mut p);
        let error = p.validate().unwrap_err().to_string();
        assert!(error.contains("Too many patterns"), "{error}");
        // Nothing was dropped to get there.
        assert!(place_rack_pattern(&mut p, id, 0.).is_ok());
        // An ordinary phrase gives way instead.
        let mut p = before;
        let mut c = Clip::new("Late", 8., 4.);
        c.link = Some(HexId::new());
        p.tracks[0].clips.push(c);
        let before = p.clone();
        p.tracks[0].clips.pop();
        sync_links(&before, &mut p);
        assert_eq!(p.patterns, before.patterns);
        p.validate().unwrap();
    }

    #[test]
    fn a_copy_without_room_for_a_new_length_stands_on_its_own() {
        let mut p = song();
        link(&mut p, &[(0, 0), (0, 2)]).unwrap();
        let mut c = p.tracks[0].clips[0].clone();
        (c.id, c.start) = (ObjectId::new(), 20.);
        p.tracks[0].clips.push(c);
        p.tracks[0].clips.swap_remove(1);
        // Copies at 0, 8 and 20, and something else right after the second.
        p.tracks[0].clips.push(Clip::new("Next", 12., 4.));
        let before = p.clone();
        let first = p.tracks[0].clips.iter().position(|c| c.start == 0.);
        p.tracks[0].clips[first.unwrap()].length = 8.;
        sync_links(&before, &mut p);
        let at = |start: f32| p.tracks[0].clips.iter().find(|c| c.start == start).unwrap();
        assert_eq!((at(0.).length, at(20.).length), (8., 8.));
        assert_eq!(at(0.).link, at(20.).link);
        assert_eq!((at(8.).length, at(8.).link), (4., None));
        assert_eq!(at(8.).notes.len(), 1);
    }
}
