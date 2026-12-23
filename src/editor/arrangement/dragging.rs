//! Clips follow the pointer while they are dragged. The song itself changes once,
//! on release, so playback and undo never see the steps in between.

use super::commands::ClipDrag;
use super::*;
use crate::edit::ClipId;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The song as it would be after a drop. It is only worked out again when the
/// snapped destination changes, so long songs drag as smoothly as short ones.
#[derive(Clone)]
struct Preview {
    /// When the button went down, so a new gesture never reuses an old song.
    pressed: Option<f64>,
    drag: ClipDrag,
    after: Option<Arc<(Project, BTreeSet<ClipId>)>>,
}

impl Studio {
    /// The clips in the hand, which leave their old place empty. Alt copies, so
    /// then the originals stay where they are.
    pub(super) fn lifted_clips(&self, ui: &Ui) -> BTreeSet<ClipId> {
        let (Some((_, _, edge)), Some(j)) = (self.drag, self.clip) else {
            return BTreeSet::new();
        };
        if edge == 0 && ui.input(|i| i.modifiers.alt) {
            return BTreeSet::new();
        }
        self.clip_ids(self.track, j)
    }

    pub(super) fn draw_dragged(
        &self,
        p: &Painter,
        drag: ClipDrag,
        rows: &folders::Rows,
        origin: Pos2,
        ppb: f32,
        row: f32,
    ) {
        let ctx = p.ctx();
        let ids = self.clip_ids(drag.anchor.0, drag.anchor.1);
        let key = Id::new("clip drag preview");
        let pressed = ctx.input(|i| i.pointer.press_start_time());
        let after = match ctx.data(|d| d.get_temp::<Preview>(key)) {
            Some(old) if old.drag == drag && pressed.is_some() && old.pressed == pressed => {
                old.after
            }
            _ => {
                let mut song = self.project.clone();
                let after = drag
                    .apply(&mut song, ids.iter().copied().collect())
                    .ok()
                    .map(|(_, placed)| Arc::new((song, placed)));
                let preview = Preview {
                    pressed,
                    drag,
                    after: after.clone(),
                };
                ctx.data_mut(|d| d.insert_temp(key, preview));
                after
            }
        };
        let paint = |song: &Project, (i, j): ClipId, by: f32, refused: bool| {
            let Some(top) = rows.positions.get(i).copied().flatten() else {
                return;
            };
            let (t, c) = (&song.tracks[i], &song.tracks[i].clips[j]);
            let rect = Rect::from_min_size(
                pos2(origin.x + (c.start + by) * ppb + 1., origin.y + top + 3.),
                vec2((c.length * ppb - 2.).max(4.), row - 6.),
            );
            draw_clip(
                p,
                rect,
                c,
                song,
                tint(c.tint, tint(t.tint, color(i))),
                ClipState::Selected,
                refused || t.disabled || t.mute || c.muted,
            );
        };
        if let Some(after) = after {
            for &id in &after.1 {
                paint(&after.0, id, 0., false);
            }
            ctx.set_cursor_icon(if drag.edge == 0 {
                CursorIcon::Grabbing
            } else {
                CursorIcon::ResizeHorizontal
            });
        } else {
            // It cannot land here. Keep it in the hand, greyed out.
            let by = if drag.edge == 0 { drag.delta } else { 0. };
            for id in ids {
                paint(&self.project, id, by, true);
            }
            ctx.set_cursor_icon(CursorIcon::NotAllowed);
        }
        let to = if drag.edge == 0 {
            drag.to
        } else {
            drag.anchor.0
        };
        if let Some(top) = rows.positions.get(to).copied().flatten() {
            let y = origin.y + top;
            p.vline(
                origin.x + drag.at * ppb,
                y..=y + row,
                Stroke::new(2_f32, ACCENT),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lab {
        ctx: Context,
        s: Studio,
    }
    impl Lab {
        /// Three clips on two keyboard tracks above an audio track.
        fn new() -> Self {
            let ctx = Context::default();
            let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
            let mut a = Track::new("Keys", Sound::Keys);
            a.clips = vec![Clip::new("Hook", 0., 4.), Clip::new("Answer", 8., 4.)].into();
            let mut b = Track::new("Pad", Sound::Pad);
            b.clips = vec![Clip::new("Bed", 0., 4.)].into();
            s.project = Project {
                tracks: vec![a, b, Track::new("Voice", Sound::Audio)],
                ..Default::default()
            };
            s.snap = 1_f32.into();
            s.select(0, None);
            let mut lab = Self { ctx, s };
            for _ in 0..3 {
                lab.tick(vec![], Modifiers::NONE);
            }
            lab
        }
        /// Run a frame and return where each named clip was painted.
        fn tick(&mut self, events: Vec<Event>, modifiers: Modifiers) -> Vec<(String, Pos2)> {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 500.))),
                events,
                modifiers,
                ..Default::default()
            };
            let s = &mut self.s;
            let out = self.ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| s.arrangement(ui));
            });
            let mut found = vec![];
            for item in out.shapes {
                if let Shape::Text(t) = &item.shape
                    && ["Hook", "Answer", "Bed"].contains(&t.galley.text())
                {
                    found.push((t.galley.text().to_owned(), t.pos));
                }
            }
            found
        }
        fn press(&mut self, at: Pos2, down: bool, modifiers: Modifiers) -> Vec<(String, Pos2)> {
            let button = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: down,
                modifiers,
            };
            self.tick(vec![Event::PointerMoved(at), button], modifiers)
        }
        fn hover(&mut self, at: Pos2, modifiers: Modifiers) -> Vec<(String, Pos2)> {
            self.tick(vec![Event::PointerMoved(at)], modifiers)
        }
    }
    fn places(found: &[(String, Pos2)], name: &str) -> Vec<Pos2> {
        found.iter().filter(|f| f.0 == name).map(|f| f.1).collect()
    }

    #[test]
    fn a_clip_follows_the_pointer_and_lands_where_it_was_shown() {
        let mut lab = Lab::new();
        let at_rest = lab.tick(vec![], Modifiers::NONE);
        let hook = places(&at_rest, "Hook")[0];
        let answer = places(&at_rest, "Answer")[0];
        let beat = (answer.x - hook.x) / 8.;
        let row = places(&at_rest, "Bed")[0].y - hook.y;
        let grip = hook + vec2(12., 4.);
        lab.press(grip, true, Modifiers::NONE);
        lab.hover(grip + vec2(2. * beat, 0.), Modifiers::NONE);
        // Still held: the clip has moved on screen, and the song has not changed.
        for beats in [3., 5., 4.] {
            let held = lab.hover(grip + vec2(beats * beat, 0.), Modifiers::NONE);
            let seen = places(&held, "Hook");
            assert_eq!(seen.len(), 1, "one clip, with no copy left behind");
            assert!((seen[0].x - hook.x - beats * beat).abs() < 1., "{seen:?}");
            assert_eq!(places(&held, "Answer"), [answer]);
            assert_eq!(lab.s.project.tracks[0].clips[0].start, 0.);
        }
        // It crosses to another track under the pointer too.
        let to = grip + vec2(6. * beat, row);
        let held = lab.hover(to, Modifiers::NONE);
        let shown = places(&held, "Hook")[0];
        assert!((shown.y - hook.y - row).abs() < 1.);
        lab.press(to, false, Modifiers::NONE);
        let after = lab.tick(vec![], Modifiers::NONE);
        assert!((places(&after, "Hook")[0] - shown).length() < 1.);
        let moved = &lab.s.project.tracks[1].clips;
        assert!(moved.iter().any(|c| c.name == "Hook" && c.start == 6.));
        assert_eq!(lab.s.project.tracks[0].clips.len(), 1);
    }

    #[test]
    fn a_group_moves_together_and_alt_leaves_the_originals() {
        let mut lab = Lab::new();
        let rest = lab.tick(vec![], Modifiers::NONE);
        let (hook, answer) = (places(&rest, "Hook")[0], places(&rest, "Answer")[0]);
        let beat = (answer.x - hook.x) / 8.;
        lab.s.select(0, Some(0));
        lab.s.clips_selected = BTreeSet::from([(0, 0), (0, 1)]);
        let grip = hook + vec2(12., 4.);
        lab.press(grip, true, Modifiers::NONE);
        lab.hover(grip + vec2(beat * 2., 0.), Modifiers::NONE);
        let held = lab.hover(grip + vec2(beat * 2., 0.), Modifiers::NONE);
        for (name, from) in [("Hook", hook), ("Answer", answer)] {
            let seen = places(&held, name);
            assert_eq!(seen.len(), 1);
            assert!((seen[0].x - from.x - beat * 2.).abs() < 1.);
        }
        let held = lab.hover(grip + vec2(beat * 2., 0.), Modifiers::ALT);
        assert_eq!(places(&held, "Hook").len(), 2);
        assert_eq!(places(&held, "Answer").len(), 2);
    }

    #[test]
    fn a_clip_that_cannot_land_stays_in_the_hand() {
        let mut lab = Lab::new();
        let rest = lab.tick(vec![], Modifiers::NONE);
        let (hook, bed) = (places(&rest, "Hook")[0], places(&rest, "Bed")[0]);
        let beat = (places(&rest, "Answer")[0].x - hook.x) / 8.;
        let grip = hook + vec2(12., 4.);
        // Notes cannot go on the audio track, two rows down.
        let to = grip + vec2(beat * 4., (bed.y - hook.y) * 2.);
        lab.press(grip, true, Modifiers::NONE);
        lab.hover(to, Modifiers::NONE);
        let held = lab.hover(to, Modifiers::NONE);
        assert_eq!(places(&held, "Hook").len(), 1);
        lab.press(to, false, Modifiers::NONE);
        assert_eq!(lab.s.project.tracks[0].clips[0].start, 0.);
        assert_eq!(lab.s.project.tracks[0].clips.len(), 2);
    }
}
