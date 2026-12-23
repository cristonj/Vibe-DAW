use super::*;
use crate::edit::{self, ClipId};
pub(crate) fn linked(p: &mut Project, ids: &[ClipId]) -> anyhow::Result<String> {
    let start = ids
        .iter()
        .map(|&(i, j)| p.tracks[i].clips[j].start)
        .fold(MAX_BEATS, f32::min);
    let end = ids
        .iter()
        .map(|&(i, j)| p.tracks[i].clips[j].end())
        .fold(0., f32::max);
    let (i, j) = ids[0];
    let mut next: Vec<_> = p.tracks.iter().map(|t| t.clips.len()).collect();
    edit::move_clips(
        p,
        ids,
        false,
        i,
        p.tracks[i].clips[j].start + end - start,
        true,
    )?;
    for &(i, j) in ids {
        edit::link(p, &[(i, j), (i, next[i])])?;
        next[i] += 1;
    }
    Ok("Duplicated as linked clips".into())
}
pub(crate) fn fade(p: &mut Project, ids: &[ClipId], auto: bool) -> anyhow::Result<String> {
    let mut pairs = vec![];
    let k = p.clock();
    for &(i, j) in ids {
        let a = &p.tracks[i].clips[j];
        if a.sample.is_none() {
            continue;
        }
        for (n, b) in p.tracks[i].clips.iter().enumerate() {
            if n == j || (!auto && ids.len() > 1 && !ids.contains(&(i, n))) {
                continue;
            }
            let (left, right, l, r) = if a.start < b.start {
                (a, b, j, n)
            } else {
                (b, a, n, j)
            };
            if left.end() < right.start || left.end() > right.end() || left.start == right.start {
                continue;
            }
            let secs = k.span(right.start.into(), left.end().into()) as f32;
            if auto && secs <= 0. {
                continue;
            }
            if !pairs.iter().any(|&(x, y, _)| x == (i, l) && y == (i, r)) {
                pairs.push(((i, l), (i, r), if secs > 0. { secs } else { 0.025 }));
            }
        }
    }
    anyhow::ensure!(
        auto || !pairs.is_empty(),
        "Choose adjacent or overlapping audio clips"
    );
    for (a, b, len) in pairs {
        edit::crossfade(p, a, b, len)?;
    }
    Ok("Crossfaded audio".into())
}
/// A clip gesture in progress, or the one just finished.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ClipDrag {
    pub anchor: ClipId,
    pub to: usize,
    pub at: f32,
    /// 0 moves the clip, 1 drags its right edge and 2 its left edge.
    pub edge: u8,
    pub delta: f32,
    pub copy: bool,
}
impl ClipDrag {
    /// Dropping a clip where it was is a click that slipped, not an edit.
    pub fn changes(&self) -> bool {
        self.delta != 0. || self.edge == 0 && (self.to != self.anchor.0 || self.copy)
    }
    /// Apply the gesture and name the clips it placed. The drop and the preview
    /// under the pointer share this, so a clip lands exactly where it was shown.
    pub fn apply(
        &self,
        p: &mut Project,
        mut ids: Vec<ClipId>,
    ) -> anyhow::Result<(String, std::collections::BTreeSet<ClipId>)> {
        if let Some(idx) = ids.iter().position(|x| *x == self.anchor) {
            ids.swap(0, idx)
        }
        if self.edge != 0 {
            let msg = edit::resize_clips(p, &ids, true, self.edge == 2, self.delta)?;
            return Ok((msg, ids.into_iter().collect()));
        }
        let msg = edit::move_clips(p, &ids, false, self.to, self.at, self.copy)?;
        let mut counts = vec![0; p.tracks.len()];
        for &(i, _) in &ids {
            counts[i + self.to - self.anchor.0] += 1;
        }
        let mut moved = std::collections::BTreeSet::new();
        for (i, n) in counts.into_iter().enumerate() {
            let len = p.tracks[i].clips.len();
            moved.extend((len - n..len).map(|j| (i, j)));
        }
        fade(p, &moved.iter().copied().collect::<Vec<_>>(), true)?;
        Ok((msg, moved))
    }
}
pub(crate) fn drop_clips(s: &mut Studio, drag: ClipDrag) {
    let ids: Vec<_> = s
        .clip_ids(drag.anchor.0, drag.anchor.1)
        .into_iter()
        .collect();
    let mut placed = Default::default();
    let done = s.arrange_edit(|p| {
        let (msg, moved) = drag.apply(p, ids)?;
        placed = moved;
        Ok(msg)
    });
    if done && drag.edge == 0 {
        s.set_clips(placed, None);
    }
}
pub(crate) fn move_selection(s: &mut Studio, anchor: ClipId, to: usize, at: f32, copy: bool) {
    let drag = ClipDrag {
        anchor,
        to,
        at,
        edge: 0,
        delta: at - s.project.tracks[anchor.0].clips[anchor.1].start,
        copy,
    };
    drop_clips(s, drag);
}
/// The order after dropping track `i` on row `to`, and where the tracks go in.
pub(crate) fn landing(s: &Studio, i: usize, to: usize) -> (Vec<usize>, usize) {
    let ids = context::track_ids(s, i);
    let mut order: Vec<_> = (0..s.project.tracks.len())
        .filter(|k| !ids.contains(k))
        .collect();
    let pos = to
        .saturating_sub(ids.iter().position(|&k| k == i).unwrap_or(0))
        .min(order.len());
    order.splice(pos..pos, ids);
    (order, pos)
}
pub(crate) fn reorder(s: &mut Studio, i: usize, to: usize) {
    let (order, _) = landing(s, i, to);
    let remap = |k| order.iter().position(|&old| old == k).unwrap();
    let clips = s
        .clips_selected
        .iter()
        .map(|&(k, j)| (remap(k), j))
        .collect();
    let primary = s.clip.map(|j| (remap(s.track), j));
    let group = s.tracks_selected.clone();
    if s.arrange_edit(|p| edit::reorder_tracks(p, &order)) {
        if s.clips_selected.is_empty() {
            s.select(remap(i), None)
        } else {
            s.set_clips(clips, primary)
        }
        s.tracks_selected = group;
    }
}
#[test]
fn linked_copies_keep_independent_positions() {
    let mut p = Project::default();
    let mut t = Track::new("Keys", Sound::Keys);
    t.clips.push(Clip::new("A", 0., 2.));
    t.clips.push(Clip::new("B", 3., 1.));
    p.tracks = vec![t];
    linked(&mut p, &[(0, 0), (0, 1)]).unwrap();
    let v = &p.tracks[0].clips;
    assert_eq!(v[2].start, 4.);
    assert_eq!(v[3].start, 7.);
    assert!(v[0].link == v[2].link && v[0].link != v[1].link);
}

#[test]
fn split_shortcut_and_failed_edit_are_transactional() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    s.select(0, Some(0));
    s.clip = Some(1);
    s.clips_selected.extend([(0, 1), (1, 0)]);
    s.beat = 12.;
    let before = s.project.clone();
    let _ = ctx.run(
        RawInput {
            events: vec![Event::Key {
                key: Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        },
        |ctx| {
            s.shortcuts(ctx);
        },
    );
    for i in 0..2 {
        assert_eq!(
            s.project.tracks[i].clips.len(),
            before.tracks[i].clips.len() + 1
        );
    }
    let split = s.project.clone();
    assert!(!s.arrange_edit(|p| edit::resize_clips(p, &[(0, 0), (1, 0)], false, true, 20.)));
    assert_eq!(s.project, split);
}
#[test]
fn move_and_copy_keep_marquee_across_tracks() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx));
    s.select(0, Some(0));
    s.clips_selected.extend([(0, 0), (1, 0)]);
    move_selection(&mut s, (1, 0), 2, 36., true);
    assert_eq!(s.clips_selected.len(), 2);
    assert!(s.clips_selected.iter().all(|&(i, j)| [1, 2].contains(&i)
        && s.project.tracks[i].clips[j].start == 28. + 8. * (i - 1) as f32));
    let primary = *s.clips_selected.first().unwrap();
    move_selection(&mut s, primary, 0, 40., false);
    assert_eq!(s.clips_selected.len(), 2);
    assert!(
        s.clips_selected
            .iter()
            .all(|&(i, j)| i < 2 && s.project.tracks[i].clips[j].start == 40. + 8. * i as f32)
    );
}
