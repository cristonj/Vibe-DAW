//! Selection gestures and group edits for clips and notes.

use super::*;
use std::collections::BTreeSet;

pub(super) fn starts_selection(hit: &Response) -> bool {
    hit.clicked() || hit.drag_started_by(PointerButton::Primary) || hit.secondary_clicked()
}

/// A plain click replaces the selection. A drag or context click inside it
/// keeps the group intact so the ensuing command can act on every member.
pub(crate) fn pick<K: Ord + Copy>(
    ids: &mut BTreeSet<K>,
    key: K,
    anchor: Option<K>,
    hit: &Response,
    extend: impl FnOnce(&mut BTreeSet<K>, K),
) -> Option<K> {
    let modifiers = hit.ctx.input(|i| i.modifiers);
    let add = modifiers.ctrl || modifiers.command;
    if hit.clicked() && add {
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
        // The pointer often slips during a click. With Ctrl held that adds too.
        if !(add && hit.drag_started_by(PointerButton::Primary)) {
            ids.clear();
        }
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

pub(crate) fn marquee(hit: &Response, p: &Painter) -> Option<Rect> {
    marquee_in(hit, p, Pos2::ZERO)
}
/// The same where the view scrolls under the drag. `origin` is where the
/// content starts on screen now.
pub(crate) fn marquee_in(hit: &Response, p: &Painter, origin: Pos2) -> Option<Rect> {
    if !hit.dragged_by(PointerButton::Primary) {
        return None;
    }
    let press = hit.ctx.input(|i| i.pointer.press_origin())?;
    let key = hit.id.with("band");
    if hit.drag_started_by(PointerButton::Primary) {
        hit.ctx.data_mut(|d| d.insert_temp(key, press - origin));
    }
    let from = hit.ctx.data(|d| d.get_temp::<Vec2>(key));
    let from = from.map_or(press, |at| origin + at);
    let rect = Rect::from_two_pos(from, hit.interact_pointer_pos()?).intersect(p.clip_rect());
    p.rect(
        rect,
        0.,
        ACCENT.gamma_multiply(0.12),
        Stroke::new(1_f32, ACCENT),
        StrokeKind::Inside,
    );
    Some(rect)
}

/// What a selection box adds to. Shift or Ctrl keeps what was picked before.
pub(crate) fn band_base<K: Clone + Send + Sync + 'static>(
    hit: &Response,
    picked: &BTreeSet<K>,
) -> BTreeSet<K> {
    let key = hit.id.with("band base");
    if hit.drag_started_by(PointerButton::Primary) {
        let keep = hit.ctx.input(|i| {
            let m = i.modifiers;
            m.shift || m.command || m.ctrl
        });
        let base = if keep {
            picked.clone()
        } else {
            BTreeSet::new()
        };
        hit.ctx.data_mut(|d| d.insert_temp(key, base));
    }
    let base = hit.ctx.data(|d| d.get_temp::<BTreeSet<K>>(key));
    base.unwrap_or_default()
}

/// How far to scroll this frame while something is held near an edge.
pub(crate) fn edge_pull(at: Pos2, view: Rect) -> Vec2 {
    let pull = |at: f32, low: f32, high: f32| {
        const ZONE: f32 = 24.;
        let past = (at - (high - ZONE)).max(0.) - (low + ZONE - at).max(0.);
        (past * 0.5).clamp(-24., 24.)
    };
    vec2(
        pull(at.x, view.left(), view.right()),
        pull(at.y, view.top(), view.bottom()),
    )
}

/// The channel controls that several tracks can share.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Mix {
    volume: f32,
    pan: f32,
    mute: bool,
    solo: bool,
}
impl Mix {
    pub(crate) fn of(t: &Track) -> Self {
        Self {
            volume: t.volume_db,
            pan: t.pan,
            mute: t.mute,
            solo: t.solo,
        }
    }
}

/// The arrow keys pressed in this frame, right and up counting forward.
fn arrows(ctx: &Context) -> (i16, i16) {
    ctx.input(|i| {
        let key = |k| i16::from(i.key_pressed(k));
        (
            key(Key::ArrowRight) - key(Key::ArrowLeft),
            key(Key::ArrowUp) - key(Key::ArrowDown),
        )
    })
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
        let m = ctx.input(|i| i.modifiers);
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let all = (m.command || m.ctrl) && key(Key::A);
        if key(Key::Escape) && self.tracks_selected.len() > 1 {
            self.tracks_selected.clear();
            self.release_track();
            return true;
        }
        match self.dock {
            Dock::Editor => {}
            Dock::Automation if all => {
                self.select_automation();
                return true;
            }
            Dock::Automation if !m.command && !m.ctrl => {
                let (x, y) = arrows(ctx);
                return (x, y) != (0, 0) && self.nudge_automation(x, y, m.alt, m.shift);
            }
            Dock::Cues if all => {
                self.cues_selected = (0..self.project.cues.len()).collect();
                return true;
            }
            Dock::Mixer | Dock::Rack if all => {
                self.tracks_selected = self.project.tracks.iter().map(|t| t.id.0).collect();
                return true;
            }
            _ => return false,
        }
        if all && self.selected().is_some() {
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
            self.picked = Picked::Nothing;
            return true;
        }
        if m.command || m.ctrl {
            return false;
        }
        let (x, y) = arrows(ctx);
        if (x, y) == (0, 0) {
            return false;
        }
        if self.note.is_none() {
            return self.picked == Picked::Clip && self.clip_arrows(x, y, m);
        }
        if m.alt {
            self.next_note(x, y);
            return true;
        }
        let at = self.selected().map_or(0., |c| c.start);
        let step = self.snap.nudge(&self.project.meter, at);
        if m.shift && y == 0 {
            self.shift_notes(0., 0, f32::from(x) * step);
        } else {
            self.shift_notes(f32::from(x) * step, 0, 0.);
            self.nudge_pitch(y * if m.shift { 12 } else { 1 });
        }
        true
    }

    /// Alt and an arrow go to the next note in that direction.
    fn next_note(&mut self, x: i16, y: i16) {
        let Some(c) = self.selected() else { return };
        let Some(from) = self.note.and_then(|i| c.notes.get(i)).copied() else {
            return;
        };
        let place = |n: &crate::model::Note| (n.start, i16::from(n.pitch));
        let (start, pitch) = place(&from);
        let ahead = |n: &crate::model::Note| {
            let (s, p) = place(n);
            if x != 0 {
                // In time order, and through a chord from the bottom up.
                let later = (s, p) > (start, pitch);
                let earlier = (s, p) < (start, pitch);
                if x > 0 { later } else { earlier }
            } else {
                (p - pitch) * y > 0
            }
        };
        let far = |n: &crate::model::Note| {
            let (s, p) = place(n);
            if x != 0 {
                ((s - start).abs(), (p - pitch).abs())
            } else {
                ((s - start).abs() + f32::from((p - pitch).abs()) * 0.25, 0)
            }
        };
        let next = (0..c.notes.len())
            .filter(|&i| ahead(&c.notes[i]))
            .min_by(|&a, &b| far(&c.notes[a]).partial_cmp(&far(&c.notes[b])).unwrap());
        if let Some(i) = next {
            self.note = Some(i);
            self.notes_selected = BTreeSet::from([i]);
        }
    }

    /// Arrows move the picked clips, with Shift they change the length and with
    /// Alt they pick the next clip.
    fn clip_arrows(&mut self, x: i16, y: i16, m: Modifiers) -> bool {
        let (i, Some(j)) = (self.track, self.clip) else {
            return false;
        };
        let Some(c) = self.project.tracks.get(i).and_then(|t| t.clips.get(j)) else {
            return false;
        };
        let (start, end) = (c.start, c.end());
        let step = self.snap.nudge(&self.project.meter, start) * f32::from(x);
        if m.alt {
            let near = |t: usize, ok: &dyn Fn(f32) -> bool| {
                let clips = &self.project.tracks[t].clips;
                (0..clips.len())
                    .filter(|&k| ok(clips[k].start))
                    .min_by(|&a, &b| {
                        let off = |k: usize| (clips[k].start - start).abs();
                        off(a).total_cmp(&off(b))
                    })
                    .map(|k| (t, k))
            };
            let count = self.project.tracks.len();
            let next = if x > 0 {
                near(i, &|s| s > start)
            } else if x < 0 {
                near(i, &|s| s < start)
            } else if y > 0 {
                (0..i).rev().find_map(|t| near(t, &|_| true))
            } else {
                (i + 1..count).find_map(|t| near(t, &|_| true))
            };
            if let Some(id) = next {
                self.set_clips(BTreeSet::from([id]), Some(id));
                self.picked = Picked::Clip;
            }
            return true;
        }
        let mut drag = arrangement::commands::ClipDrag {
            anchor: (i, j),
            to: i,
            at: start,
            edge: 0,
            delta: 0.,
            copy: false,
        };
        if m.shift && x != 0 {
            drag.edge = 1;
            // Down to one step. A clip that is already shorter stays as it is.
            let least = self.snap.nudge(&self.project.meter, start) - (end - start);
            drag.delta = step.max(least.min(0.));
        } else if x != 0 {
            // The first of the picked clips stops at the start of the song.
            let ids = self.clip_ids(i, j);
            let first = ids
                .iter()
                .map(|&(t, k)| self.project.tracks[t].clips[k].start)
                .fold(f32::MAX, f32::min);
            drag.delta = step.max(-first);
            drag.at = start + drag.delta;
        } else {
            // The next track that can hold it.
            let audio = self.project.tracks[i].sound == Sound::Audio;
            let fits = |t: &usize| {
                let t = &self.project.tracks[*t];
                !t.bus && (t.sound == Sound::Audio) == audio
            };
            let to = if y > 0 {
                (0..i).rev().find(fits)
            } else {
                (i + 1..self.project.tracks.len()).find(fits)
            };
            let Some(to) = to else { return true };
            drag.to = to;
        }
        if drag.changes() {
            arrangement::commands::drop_clips(self, drag);
            self.picked = Picked::Clip;
        }
        true
    }

    pub(crate) fn split_selection(&mut self) {
        let ids = self.target_clips();
        if ids.is_empty() {
            self.status = "Select a clip to split".into();
            return;
        }
        let at = self.beat;
        self.arrange_edit(|p| crate::edit::split_clips(p, &ids, true, &[at]));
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

    /// Moves the starts of the selected notes and keeps their ends.
    pub(super) fn trim_starts(&mut self, mut by: f32) {
        let ids = self.note_indices();
        let Some(c) = self.selected_mut() else { return };
        for &i in &ids {
            let n = c.notes[i];
            by = by.clamp(-n.start, (n.duration - MIN_NOTE_BEATS).max(0.));
        }
        for i in ids {
            let n = &mut c.notes[i];
            n.start += by;
            n.duration -= by;
        }
    }
    /// Changes the velocity of the selected notes together, so accents stay.
    pub(crate) fn shift_velocities(&mut self, mut by: f32) {
        let ids = self.note_indices();
        let Some(c) = self.selected_mut() else { return };
        for &i in &ids {
            let v = c.notes[i].velocity;
            by = by.clamp((0.05 - v).min(0.), (1. - v).max(0.));
        }
        for i in ids {
            c.notes[i].velocity += by;
        }
    }

    pub(crate) fn clip_ids(&self, i: usize, j: usize) -> BTreeSet<(usize, usize)> {
        if self.clips_selected.contains(&(i, j)) {
            self.clips_selected.clone()
        } else {
            BTreeSet::from([(i, j)])
        }
    }

    pub(crate) fn set_clips(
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
        // Only a picked clip joins the group, not one that is merely shown.
        let held = self.clip.filter(|_| self.picked == Picked::Clip);
        let mut ids = held
            .map(|k| self.clip_ids(self.track, k))
            .unwrap_or_default();
        let key = (i, j);
        let anchor = held.map(|k| (self.track, k));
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

    /// Tracks picked together with this one. A single track stands alone.
    pub(crate) fn tracks_with(&self, i: usize) -> Vec<usize> {
        let ids: Vec<_> = self
            .project
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| self.tracks_selected.contains(&t.id.0))
            .map(|(k, _)| k)
            .collect();
        if ids.contains(&i) { ids } else { vec![i] }
    }

    pub(crate) fn track_lit(&self, i: usize) -> bool {
        i == self.track
            || self
                .project
                .tracks
                .get(i)
                .is_some_and(|t| self.tracks_selected.contains(&t.id.0))
    }

    /// Ctrl adds or removes one track, Shift takes everything in between.
    pub(crate) fn pick_track(&mut self, i: usize, hit: &Response) {
        let mut ids: BTreeSet<_> = self.tracks_with(self.track).into_iter().collect();
        let first = pick(&mut ids, i, Some(self.track), hit, |ids, from| {
            ids.extend(from.min(i)..=from.max(i))
        });
        let at = first.unwrap_or(i);
        self.show_track(at);
        self.picked = Picked::Track;
        if ids.len() > 1 {
            self.tracks_selected = ids.iter().map(|&k| self.project.tracks[k].id.0).collect();
        }
    }

    /// The other tracks take on what was just changed on this one.
    pub(crate) fn share_mix(&mut self, i: usize, old: Mix) {
        let new = Mix::of(&self.project.tracks[i]);
        if new == old {
            return;
        }
        for k in self.tracks_with(i) {
            if k == i {
                continue;
            }
            let t = &mut self.project.tracks[k];
            if new.mute != old.mute {
                t.mute = new.mute;
            }
            if new.solo != old.solo {
                t.solo = new.solo;
            }
            t.volume_db = (t.volume_db + new.volume - old.volume).clamp(-60., 12.);
            t.pan = (t.pan + new.pan - old.pan).clamp(-1., 1.);
        }
    }

    /// Cues picked together with this one, in descending order for removal.
    pub(crate) fn cues_with(&self, i: usize) -> Vec<usize> {
        if self.cues_selected.contains(&i) {
            self.cues_selected.iter().rev().copied().collect()
        } else {
            vec![i]
        }
    }

    pub(crate) fn remove_cues(&mut self, i: usize) {
        for k in self.cues_with(i) {
            if k < self.project.cues.len() {
                self.project.cues.remove(k);
            }
        }
        self.cues_selected.clear();
        self.selected_cue = i.min(self.project.cues.len().saturating_sub(1));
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
        match self.edit_target() {
            EditTarget::Tracks(ids) => {
                self.arrange_edit(|p| crate::edit::duplicate_tracks(p, &ids, true));
                return;
            }
            EditTarget::Nothing => {
                self.status = "Select a clip or track to duplicate".into();
                return;
            }
            EditTarget::Notes | EditTarget::Clips(_) => {}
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
        self.status = self.undo_note("Duplicated clip");
    }

    pub fn delete_selection(&mut self) {
        if self.dock == Dock::Automation {
            self.delete_automation_point();
            return;
        }
        if self.dock == Dock::Cues {
            self.remove_cues(self.selected_cue);
            return;
        }
        match self.edit_target() {
            EditTarget::Tracks(ids) => self.delete_tracks(&ids),
            // The mixer and rack show no clips, so their keys leave clips alone.
            _ if matches!(self.dock, Dock::Mixer | Dock::Rack) => {}
            EditTarget::Nothing => {}
            EditTarget::Notes => {
                let ids = self.note_indices();
                if let Some(c) = self.selected_mut() {
                    for i in ids.into_iter().rev() {
                        c.notes.remove(i);
                    }
                }
                self.note = None;
                self.notes_selected.clear();
                self.release_track();
            }
            EditTarget::Clips(ids) => {
                for (i, j) in ids.into_iter().rev() {
                    self.project.tracks[i].clips.remove(j);
                }
                self.clips_selected.clear();
                self.clip = None;
                self.picked = Picked::Nothing;
            }
        }
    }

    pub(crate) fn delete_tracks(&mut self, ids: &[usize]) {
        let name = match ids {
            &[i] => self.project.tracks.get(i).map(|t| t.name.clone()),
            _ => None,
        };
        if self.arrange_edit(|p| crate::edit::delete_tracks(p, ids)) {
            self.show_track(ids[0]);
            if let Some(name) = name {
                self.status = format!("Deleted track {name}");
            }
        }
    }
}
