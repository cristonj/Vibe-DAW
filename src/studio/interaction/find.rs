//! Find and replace.

use super::*;
use crate::studio::shortcuts::Command;

#[test]
fn enter_steps_through_matches_and_replace_says_how_many() {
    let mut h = Harness::new(1440., 1.);
    let mut p = Project::demo();
    p.tracks.truncate(1);
    p.tracks[0].name = "Lead".into();
    p.tracks[0].clips.clear();
    for (i, name) in ["Chorus", "Verse", "Last chorus"].into_iter().enumerate() {
        p.tracks[0].clips.push(Clip::new(name, 8. * i as f32, 4.));
    }
    p.cues.clear();
    h.studio.reset(p, None);
    h.studio.run_command(&h.ctx.clone(), Command::Find);
    h.tick(vec![]);
    let out = h.tick(vec![]);
    let find = Harness::ink(&out, "Find");
    h.click_at(find.right_center() + vec2(40., 0.));
    h.tick(vec![Event::Text("CHORUS".into())]);
    let out = h.tick(vec![]);
    Harness::ink(&out, "2 matches");
    Harness::ink(&out, "Bar 5 · Lead · Last chorus");
    let mut seen = vec![];
    for _ in 0..3 {
        h.key(Key::Enter);
        h.tick(vec![]);
        seen.push(h.studio.beat);
    }
    assert_eq!(seen, [0., 16., 0.], "steps, then starts over");
    assert_eq!(h.studio.clip, Some(0));
    h.click("Replace 2");
    assert_eq!(h.studio.project.tracks[0].clips[2].name, "Last ");
    h.studio.perform(Action::Undo).unwrap();
    assert_eq!(h.studio.project.tracks[0].clips[0].name, "Chorus");
}
