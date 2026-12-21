use super::*;
/// Collect alternate recordings behind the first clip.
pub fn collect_takes(p: &mut Project, ids: &[ClipId]) -> Result<String> {
    let mut set = selection(p, ids, false)?;
    ensure!(set.len() > 1, "Select at least two recordings");
    let (i, j) = ids[0];
    set.remove(&(i, j));
    let c = clip(p, ids[0])?;
    sample(p, c)?;
    let a = c.start;
    for &id in &set {
        let x = clip(p, id)?;
        let take = Take {
            name: x.name.clone(),
            sample: sample(p, x)?,
            offset: x.offset,
            rating: 0,
        };
        p.tracks[i].clips[j].takes.push(take)
    }
    remove(p, set);
    done(p, "Collected takes", a)
}
/// Swap the active recording with a stored take.
pub fn choose_take(p: &mut Project, id: ClipId, index: usize) -> Result<String> {
    let c = clip(p, id)?;
    let a = c.start;
    sample(p, c)?;
    let c = &mut p.tracks[id.0].clips[id.1];
    let t = c.takes.get_mut(index).context("Choose an available take")?;
    std::mem::swap(&mut c.name, &mut t.name);
    std::mem::swap(c.sample.as_mut().unwrap(), &mut t.sample);
    std::mem::swap(&mut c.offset, &mut t.offset);
    t.rating = 0;
    done(p, "Chose take", a)
}
/// Rate an alternative 0 to 5, or delete it with None.
pub fn edit_take(p: &mut Project, id: ClipId, index: usize, rating: Option<u8>) -> Result<String> {
    ensure!(
        index < clip(p, id)?.takes.len() && rating.is_none_or(|r| r <= 5),
        "Select a take and a rating from 0 to 5"
    );
    let c = &mut p.tracks[id.0].clips[id.1];
    let a = c.start;
    if let Some(r) = rating {
        c.takes[index].rating = r
    } else {
        c.takes.remove(index);
    }
    done(p, "Edited takes", a)
}
/// Comp a beat range and overlap internal seams by up to five milliseconds.
pub fn comp(p: &mut Project, (i, j): ClipId, index: usize, a: f32, b: f32) -> Result<String> {
    range(a, b)?;
    let c = clip(p, (i, j))?;
    ensure!(
        a >= c.start && b <= c.end() && index < c.takes.len(),
        "Choose a stored take and a range inside the clip"
    );
    let offset = usize::from(a > c.start);
    let v = clips::parts(p, c, &[a, b])?;
    let count = v.len();
    p.tracks[i].clips.splice(j..=j, v);
    choose_take(p, (i, j + offset), index)?;
    for n in j..j + count - 1 {
        let l = &p.tracks[i].clips[n];
        let r = &p.tracks[i].clips[n + 1];
        let k = p.clock();
        let f = 0.005f32
            .min(r.offset)
            .min(k.span(l.start.into(), l.end().into()) as f32 / 3.)
            .min(k.span(r.start.into(), r.end().into()) as f32 / 3.);
        if f > 0. {
            crossfade(p, (i, n), (i, n + 1), f)?;
        }
    }
    done(p, "Comped takes", a)
}
/// Discard hidden alternatives.
pub fn flatten(p: &mut Project, ids: &[ClipId]) -> Result<String> {
    change(p, ids, false, "Flattened takes", |c| {
        c.takes.clear();
        Ok(())
    })
}
