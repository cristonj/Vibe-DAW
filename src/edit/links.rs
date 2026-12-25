use super::*;
pub(super) fn content(dst: &mut Clip, src: &Clip) {
    let mut x = src.clone();
    x.id = dst.id;
    x.start = dst.start;
    x.muted = dst.muted;
    x.name = dst.name.clone();
    x.tint = dst.tint;
    x.group = dst.group;
    x.link = dst.link;
    *dst = x;
}
/// Propagate changed content by stable identity, preserving instance properties.
/// Linked clips are always equally long. A clip that no longer can be keeps what
/// it plays and stands on its own: a part of a rack pattern that was resized by
/// itself, or a copy without room for the new length.
pub fn sync_links(before: &Project, after: &mut Project) {
    let old: std::collections::HashMap<_, _> = before
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .map(|c| (c.id.0, c))
        .collect();
    let mut changed = std::collections::HashMap::new();
    let mut lengths = None;
    let mut apart = vec![];
    for (i, t) in after.tracks.iter().enumerate() {
        for (j, c) in t.clips.iter().enumerate() {
            let Some(g) = c.link else { continue };
            let prev = old.get(&c.id.0).copied();
            if prev.is_none_or(|prev| prev.length != c.length) {
                let lengths = lengths.get_or_insert_with(|| racks::rack_lengths(after));
                if (lengths.get(&g)).is_some_and(|l| (l - c.length).abs() >= racks::NEAR) {
                    apart.push((i, j));
                    continue;
                }
            }
            if let Some(prev) = prev {
                let mut test = c.clone();
                content(&mut test, prev);
                if test != *c {
                    changed.entry(g).or_insert_with(|| c.clone());
                }
            }
        }
    }
    for (i, j) in apart {
        after.tracks[i].clips[j].link = None;
    }
    for t in &mut after.tracks {
        for j in 0..t.clips.len() {
            let c = &t.clips[j];
            if let Some(src) = c.link.and_then(|g| changed.get(&g))
                && c.sample.is_some() == src.sample.is_some()
            {
                if c.length == src.length || t.fits(c.start, src.length, Some(j)) {
                    content(&mut t.clips[j], src)
                } else {
                    t.clips[j].link = None;
                }
            }
        }
    }
    patterns::keep(before, after);
}
/// Share the first clip's content across the selection.
pub fn link(p: &mut Project, ids: &[ClipId]) -> Result<String> {
    ensure!(ids.len() > 1, "Select two or more clips to link");
    let src = clip(p, ids[0])?.clone();
    let g = src.link.unwrap_or_else(HexId::new);
    change(p, ids, false, "Linked clips", |c| {
        ensure!(
            c.sample.is_some() == src.sample.is_some(),
            "Link only clips of the same type"
        );
        content(c, &src);
        c.link = Some(g);
        Ok(())
    })
}
/// Detach instances without changing their sound.
pub fn make_unique(p: &mut Project, ids: &[ClipId]) -> Result<String> {
    change(p, ids, false, "Unlinked clips", |c| {
        c.link = None;
        Ok(())
    })
}
/// Assign a fresh selection group, or clear existing membership.
pub fn group(p: &mut Project, ids: &[ClipId], on: bool) -> Result<String> {
    let g = on.then(HexId::new);
    change(
        p,
        ids,
        !on,
        if on {
            "Grouped clips"
        } else {
            "Ungrouped clips"
        },
        |c| {
            c.group = g;
            Ok(())
        },
    )
}
