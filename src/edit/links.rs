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
pub fn sync_links(before: &Project, after: &mut Project) {
    let old: std::collections::HashMap<_, _> = before
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .map(|c| (c.id.0, c))
        .collect();
    let mut changed = std::collections::HashMap::new();
    for c in after.tracks.iter().flat_map(|t| t.clips.iter()) {
        if let Some(g) = c.link
            && let Some(&prev) = old.get(&c.id.0)
        {
            let mut test = c.clone();
            content(&mut test, prev);
            if test != *c {
                changed.entry(g).or_insert_with(|| c.clone());
            }
        }
    }
    for t in &mut after.tracks {
        for j in 0..t.clips.len() {
            let c = &t.clips[j];
            if let Some(src) = c.link.and_then(|g| changed.get(&g))
                && c.sample.is_some() == src.sample.is_some()
                && t.fits(c.start, src.length, Some(j))
            {
                content(&mut t.clips[j], src)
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
