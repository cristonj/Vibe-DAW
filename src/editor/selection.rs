//! Selection gestures and group edits for clips and notes.

use super::*;
use std::collections::BTreeSet;

pub(super) fn starts_selection(hit: &Response) -> bool {
    hit.clicked() || hit.drag_started_by(PointerButton::Primary) || hit.secondary_clicked()
}

/// A plain click replaces the selection. A drag or context click inside it
/// keeps the group intact so the ensuing command can act on every member.
fn pick<K: Ord + Copy>(
    ids: &mut BTreeSet<K>,
    key: K,
    anchor: Option<K>,
    hit: &Response,
    extend: impl FnOnce(&mut BTreeSet<K>, K),
) -> Option<K> {
    let modifiers = hit.ctx.input(|i| i.modifiers);
    if hit.clicked() && (modifiers.ctrl || modifiers.command) {
        if !ids.insert(key) {
            ids.remove(&key);
            return ids.first().copied();
        }
    } else if hit.clicked()
        && modifiers.shift
        && let Some(start) = anchor
    {
        extend(ids, start);
        return anchor;
    } else if hit.clicked() || !ids.contains(&key) {
        ids.clear();
        ids.insert(key);
    }
    Some(key)
}

pub(super) fn pick_note(
    ids: &mut BTreeSet<usize>,
    index: usize,
    anchor: Option<usize>,
    hit: &Response,
    notes: &[Note],
) -> Option<usize> {
    pick(ids, index, anchor, hit, |ids, start| {
        let a = notes[start].start;
        let b = notes[index].start;
        let range = a.min(b)..=a.max(b);
        ids.extend(
            notes
                .iter()
                .enumerate()
                .filter(|(_, n)| range.contains(&n.start))
                .map(|(i, _)| i),
        );
    })
}

pub(super) fn marquee(hit: &Response, p: &Painter) -> Option<Rect> {
    if !hit.dragged_by(PointerButton::Primary) {
        return None;
    }
    let rect = Rect::from_two_pos(
        hit.ctx.input(|i| i.pointer.press_origin())?,
        hit.interact_pointer_pos()?,
    )
    .intersect(p.clip_rect());
    p.rect(
        rect,
        0.,
        ACCENT.gamma_multiply(0.12),
        Stroke::new(1_f32, ACCENT),
        StrokeKind::Inside,
    );
    Some(rect)
}

impl Studio {
    pub(super) fn note_indices(&self) -> Vec<usize> {
        let len = self.selected().map_or(0, |c| c.notes.len());
        let Some(i) = self.note else {
            return (0..len).collect();
        };
        if i >= len {
            return Vec::new();
        }
        if self.notes_selected.contains(&i) {
            self.notes_selected.range(..len).copied().collect()
        } else {
            vec![i]
        }
    }

    pub(crate) fn selection_keys(&mut self, ctx: &Context) -> bool {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ctx.data_mut(|d| d.insert_temp(Id::new("find-song"), true));
            return true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::S))
            && let Some(j) = self.clip
        {
            let ids: Vec<_> = self.clip_ids(self.track, j).into_iter().collect();
            let at = self.beat;
            self.arrange_edit(|p| crate::edit::split_clips(p, &ids, true, &[at]));
            return true;
        }
        if self.dock != Dock::Editor {
            return false;
        }
        let m = ctx.input(|i| i.modifiers);
        let key = |k| ctx.input(|i| i.key_pressed(k));
        if (m.command || m.ctrl) && key(Key::A) && self.selected().is_some() {
            self.note_command(
                note_menu::Command::Action("Select all"),
                ctx,
                0.,
                0,
                &mut None,
            );
            return true;
        }
        if key(Key::Escape) {
            self.note = None;
            self.notes_selected.clear();
            self.clips_selected.clear();
            return true;
        }
        if self.note.is_none() || m.command || m.ctrl {
            return false;
        }
        let dt = (key(Key::ArrowRight) as i16 - key(Key::ArrowLeft) as i16) as f32 * self.snap;
        let dp =
            (key(Key::ArrowUp) as i16 - key(Key::ArrowDown) as i16) * if m.shift { 12 } else { 1 };
        if dt == 0. && dp == 0 {
            return false;
        }
        self.shift_notes(dt, dp, 0.);
        true
    }

    pub(super) fn shift_notes(&mut self, mut dt: f32, mut dp: i16, mut resize: f32) {
        let ids = self.note_indices();
        let Some(c) = self.selected_mut() else { return };
        for &i in &ids {
            let n = c.notes[i];
            let room = (c.length - n.start - n.duration).max(0.);
            dt = dt.clamp(-n.start, room);
            dp = dp.clamp(-i16::from(n.pitch), 127 - i16::from(n.pitch));
            resize = resize.clamp((MIN_NOTE_BEATS - n.duration).min(0.), room);
        }
        for i in ids {
            let n = &mut c.notes[i];
            n.start += dt;
            n.pitch = (i16::from(n.pitch) + dp) as u8;
            n.duration += resize;
        }
    }

    pub(super) fn clip_ids(&self, i: usize, j: usize) -> BTreeSet<(usize, usize)> {
        if self.clips_selected.contains(&(i, j)) {
            self.clips_selected.clone()
        } else {
            BTreeSet::from([(i, j)])
        }
    }

    pub(super) fn set_clips(
        &mut self,
        ids: BTreeSet<(usize, usize)>,
        primary: Option<(usize, usize)>,
    ) {
        if let Some((i, j)) = primary
            .filter(|k| ids.contains(k))
            .or_else(|| ids.first().copied())
        {
            self.select(i, Some(j));
        } else {
            self.select(self.track, None)
        }
        self.clips_selected = ids;
        self.dock = Dock::Editor;
    }

    pub(super) fn pick_clip(&mut self, i: usize, j: usize, hit: &Response) {
        let mut ids = self
            .clip
            .map(|k| self.clip_ids(self.track, k))
            .unwrap_or_default();
        let key = (i, j);
        let anchor = self.clip.map(|k| (self.track, k));
        pick(&mut ids, key, anchor, hit, |ids, (_, k)| {
            let a = self.project.tracks[self.track].clips[k].start;
            let b = self.project.tracks[i].clips[j].start;
            for (t, track) in self
                .project
                .tracks
                .iter()
                .enumerate()
                .take(i.max(self.track) + 1)
                .skip(i.min(self.track))
            {
                for (n, c) in track.clips.iter().enumerate() {
                    if (a.min(b)..=a.max(b)).contains(&c.start) {
                        ids.insert((t, n));
                    }
                }
            }
        });
        if let Some(group) = self.project.tracks[i].clips[j].group {
            let add = ids.contains(&key);
            for (a, t) in self.project.tracks.iter().enumerate() {
                for (b, c) in t.clips.iter().enumerate() {
                    if c.group == Some(group) {
                        if add {
                            ids.insert((a, b));
                        } else {
                            ids.remove(&(a, b));
                        }
                    }
                }
            }
        }
        self.set_clips(ids, Some(key));
    }

    pub(super) fn duplicate_clips(&mut self) {
        let mut left = f32::INFINITY;
        let mut right = 0_f32;
        for &(i, j) in &self.clips_selected {
            let c = &self.project.tracks[i].clips[j];
            left = left.min(c.start);
            right = right.max(c.end());
        }
        let mut copies = vec![];
        for &(i, j) in &self.clips_selected {
            let t = &self.project.tracks[i];
            let mut c = t.clips[j].clone();
            c.id = crate::model::ObjectId::new();
            c.start = right + (c.start - left);
            if !t.fits(c.start, c.length, None) {
                self.status = "No room for the duplicated clips".into();
                return;
            }
            copies.push((i, c));
        }
        let mut ids = BTreeSet::new();
        for (i, c) in copies {
            let t = &mut self.project.tracks[i];
            ids.insert((i, t.clips.len()));
            t.clips.push(c);
        }
        self.set_clips(ids, None);
        self.suggest_after_clips();
    }

    /// Offer more of the tracks whose clips were just placed.
    pub(super) fn suggest_after_clips(&mut self) {
        let ids = match self.clip {
            Some(j) => self.clip_ids(self.track, j),
            None => return,
        };
        let end = ids
            .iter()
            .filter_map(|&(i, j)| self.project.tracks.get(i)?.clips.get(j))
            .map(Clip::end)
            .fold(0., f32::max);
        self.ghost.arrange(end, ids.into_iter().map(|(i, _)| i));
    }
}

impl Studio {
    pub fn duplicate(&mut self) {
        if matches!(self.dock, Dock::Cues | Dock::Automation) {
            return;
        }
        if self.clips_selected.len() > 1 {
            self.duplicate_clips();
            return;
        }
        let Some(mut c) = self.selected().cloned() else {
            return;
        };
        c.id = crate::model::ObjectId::new();
        c.start = c.end();
        let t = &mut self.project.tracks[self.track];
        if !t.fits(c.start, c.length, None) {
            self.status = if c.end() > MAX_BEATS {
                "Cannot duplicate past the end of the timeline".into()
            } else {
                format!(
                    "Cannot duplicate · bars {}–{} are occupied",
                    self.project.meter.bar_at(c.start),
                    self.project.meter.bar_before(c.end())
                )
            };
            return;
        }
        t.clips.push(c);
        let id = t.clips.len() - 1;
        self.select(self.track, Some(id));
        self.suggest_after_clips();
        self.status = shortcut!("Duplicated clip · ", "D").into()
    }

    pub fn delete_selection(&mut self) {
        if self.dock == Dock::Automation {
            self.delete_automation_point();
            return;
        }
        if self.dock == Dock::Cues {
            if self.selected_cue < self.project.cues.len() {
                self.project.cues.remove(self.selected_cue);
            }
            return;
        }
        if self.dock == Dock::Mixer {
            return;
        }
        if self.note.is_some() {
            let ids = self.note_indices();
            if let Some(c) = self.selected_mut() {
                for i in ids.into_iter().rev() {
                    c.notes.remove(i);
                }
            }
            self.note = None;
            self.notes_selected.clear();
            return;
        }
        if self.clips_selected.len() > 1 {
            for (i, j) in std::mem::take(&mut self.clips_selected).into_iter().rev() {
                self.project.tracks[i].clips.remove(j);
            }
            self.clip = None;
            return;
        }
        self.clips_selected.clear();
        if let Some(i) = self.clip.take()
            && let Some(t) = self.project.tracks.get_mut(self.track)
            && i < t.clips.len()
        {
            t.clips.remove(i);
        }
    }
}
