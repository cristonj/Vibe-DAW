//! Picking, deleting and undoing edits in the arrangement.

use super::*;

fn clips(s: &Studio) -> usize {
    s.project.tracks.iter().map(|t| t.clips.len()).sum()
}

impl Harness {
    /// The demo with its first track named "Header", and where to click it.
    fn arrangement() -> (Self, Pos2) {
        let mut h = Harness::new(1440., 1.);
        h.studio.reset(Project::demo(), None);
        h.studio.project.tracks[0].name = "Header".into();
        h.studio.dock = Dock::Editor;
        h.tick(vec![]);
        let out = h.tick(vec![]);
        let pos = Harness::spots(&out, "Header")
            .into_iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        (h, pos)
    }
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.tick(vec![Event::Text(c.into())]);
        }
    }
    pub(super) fn undo(&mut self) {
        self.studio.perform(Action::Undo).unwrap();
        self.tick(vec![]);
    }
}

#[test]
fn delete_after_a_header_click_removes_the_track_and_undo_restores_it() {
    let (mut h, header) = Harness::arrangement();
    let before = h.studio.project.clone();
    h.pick(header, Modifiers::NONE);
    assert_eq!(h.studio.clip, Some(0), "the first clip stays in view");
    assert_eq!(h.studio.edit_target(), EditTarget::Tracks(vec![0]));
    h.key(Key::Delete);
    assert_eq!(h.studio.project.tracks.len(), before.tracks.len() - 1);
    let kept = Track {
        tint: Some([13, 235, 165]),
        ..before.tracks[1].clone()
    };
    assert_eq!(track_color(&before.tracks[1], 1), tint(kept.tint, FG));
    assert_eq!(h.studio.project.tracks[0], kept);
    assert!(h.studio.last_status.contains("Header"));
    let left = h.studio.project.clone();
    h.key(Key::Delete);
    assert!(
        h.studio.project == left,
        "a second press has nothing picked"
    );
    h.undo();
    assert!(h.studio.project == before);
}

#[test]
fn delete_and_split_ignore_a_clip_that_was_never_picked() {
    let (mut h, _) = Harness::arrangement();
    let before = h.studio.project.clone();
    assert_eq!(h.studio.edit_target(), EditTarget::Nothing);
    h.studio.beat = 2.;
    for key in [Key::Delete, Key::S] {
        h.key(key);
        assert!(h.studio.project == before);
    }
    h.studio.duplicate();
    assert!(h.studio.project == before);
}

#[test]
fn a_picked_clip_is_deleted_once_and_undo_picks_it_again() {
    let (mut h, _) = Harness::arrangement();
    let count = clips(&h.studio);
    h.studio.select(0, Some(1));
    h.key(Key::Delete);
    h.key(Key::Delete);
    assert_eq!(clips(&h.studio), count - 1);
    h.undo();
    assert_eq!(clips(&h.studio), count);
    assert_eq!(h.studio.edit_target(), EditTarget::Clips(vec![(0, 1)]));
}

#[test]
fn deleting_notes_after_a_header_click_never_reaches_the_track() {
    let (mut h, header) = Harness::arrangement();
    let (tracks, count) = (h.studio.project.tracks.len(), clips(&h.studio));
    h.pick(header, Modifiers::NONE);
    h.studio.note = Some(0);
    h.studio.notes_selected.insert(0);
    h.key(Key::Delete);
    h.key(Key::Delete);
    assert_eq!(h.studio.project.tracks.len(), tracks);
    assert_eq!(clips(&h.studio), count);
}

#[test]
fn typing_is_one_undo_step_until_a_pause() {
    let mut h = Harness::lyrics();
    h.click("Lyric");
    h.tick(vec![]);
    let text = |h: &Harness| h.studio.project.cues[0].text.clone();
    let empty = text(&h);
    h.type_text("moon");
    assert_eq!(text(&h), "moon");
    for _ in 0..70 {
        h.tick(vec![]);
    }
    h.type_text("light");
    assert_eq!(text(&h), "moonlight");
    h.undo();
    assert_eq!(text(&h), "moon");
    h.undo();
    assert_eq!(text(&h), empty);
    h.undo();
    assert!(h.studio.project.cues.is_empty());
}

#[test]
fn a_folder_name_applies_when_its_field_goes_away() {
    let (mut h, _) = Harness::arrangement();
    let ids = vec![h.studio.project.tracks[0].id.0];
    // The menu and its field are gone in the next frame.
    let draw = |h: &mut Harness, events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
            events,
            ..Default::default()
        };
        let ids = ids.clone();
        let _ = h.ctx.run(raw, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                crate::studio::typing::folder_field(ui, ids.clone(), "");
            });
            h.studio.settle_folder(ctx);
        });
    };
    draw(&mut h, vec![]);
    draw(
        &mut h,
        vec![Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    draw(&mut h, vec![]);
    for c in ["B", "a", "n", "d"] {
        draw(&mut h, vec![Event::Text(c.into())]);
        assert_eq!(h.studio.project.tracks[0].folder, "");
    }
    h.tick(vec![]);
    assert_eq!(h.studio.project.tracks[0].folder, "Band");
    h.undo();
    assert_eq!(h.studio.project.tracks[0].folder, "");
}

#[test]
fn tracks_keep_their_colors_when_the_list_changes() {
    let mut h = Harness::new(1440., 1.);
    let song = Project {
        tracks: (0..8)
            .map(|i| Track::new(&format!("T{i}"), Sound::Keys))
            .collect(),
        ..Project::default()
    };
    let shown = |p: &Project| -> std::collections::HashMap<u64, Color32> {
        let rows = p.tracks.iter().enumerate();
        rows.map(|(i, t)| (t.id.0, track_color(t, i))).collect()
    };
    let old = shown(&song);
    h.studio.reset(song, None);
    h.tick(vec![]);
    assert!(!h.studio.dirty, "opening an old song changes nothing");
    let same = |now: &std::collections::HashMap<u64, Color32>| {
        old.iter().all(|(id, c)| now.get(id).is_none_or(|n| n == c))
    };

    let before = h.studio.project.clone();
    let mut after = before.clone();
    after.tracks.insert(0, Track::new("New", Sound::Bass));
    settle_colors(&before, &mut after);
    let now = shown(&after);
    assert!(same(&now));
    // Six colors among eight tracks: the new one takes the farthest repeat.
    let own = track_color(&after.tracks[0], 0);
    assert!((1..5).all(|i| track_color(&after.tracks[i], i) != own));

    let before = after.clone();
    after.tracks.swap(1, 6);
    after.tracks.remove(3);
    settle_colors(&before, &mut after);
    assert!(same(&shown(&after)));
}
