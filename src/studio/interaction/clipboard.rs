//! Copy, cut and paste from the keyboard.

use super::*;

impl Harness {
    fn copied(out: &FullOutput) -> Option<String> {
        out.platform_output.commands.iter().find_map(|c| match c {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
    }
    /// Two empty instrument tracks and one clip of notes at the start.
    fn sketch() -> Self {
        let mut h = Harness::new(1440., 1.);
        let mut p = Project::demo();
        p.tracks.truncate(2);
        for t in &mut *p.tracks {
            t.sound = Sound::Keys;
            t.clips.clear();
        }
        let mut c = Clip::new("Part", 0., 4.);
        c.add(60, 0., 1., 0.8);
        c.add(64, 1., 1., 0.8);
        p.tracks[0].clips.push(c);
        h.studio.reset(p, None);
        h.studio.dock = Dock::Editor;
        h.tick(vec![]);
        h.tick(vec![]);
        h
    }
}

#[test]
fn clips_copy_paste_at_the_playhead_and_undo() {
    let mut h = Harness::sketch();
    h.studio.select(0, Some(0));
    let out = h.tick(vec![Event::Copy]);
    let text = Harness::copied(&out).unwrap();
    assert_eq!(text, "Vibe · 1 clip");
    h.studio.beat = 4.5;
    h.tick(vec![Event::Paste(text.clone())]);
    let clips = &h.studio.project.tracks[0].clips;
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[1].start, 4.5, "the playhead is not snapped");
    assert_ne!(clips[1].id.0, clips[0].id.0);
    assert_eq!(clips[1].notes, clips[0].notes);
    // The same place again is taken.
    let before = h.studio.project.clone();
    h.tick(vec![Event::Paste(text.clone())]);
    assert!(h.studio.project == before);
    assert!(
        h.studio.last_status.contains("bar 2"),
        "{}",
        h.studio.last_status
    );
    h.tick(vec![Event::Paste("words from elsewhere".into())]);
    assert!(h.studio.project == before);
    h.studio.perform(Action::Undo).unwrap();
    h.tick(vec![]);
    assert_eq!(h.studio.project.tracks[0].clips.len(), 1);
    h.studio.select(0, Some(0));
    h.tick(vec![Event::Cut]);
    assert!(h.studio.project.tracks[0].clips.is_empty());
    h.studio.show_track(1);
    h.studio.beat = 0.;
    h.tick(vec![Event::Paste(text)]);
    assert_eq!(h.studio.project.tracks[1].clips.len(), 1);
}

#[test]
fn notes_paste_at_the_playhead_or_after_the_selection() {
    let mut h = Harness::sketch();
    h.studio.select(0, Some(0));
    h.studio.note = Some(1);
    h.studio.notes_selected.insert(1);
    let text = Harness::copied(&h.tick(vec![Event::Copy])).unwrap();
    assert_eq!(text, "Vibe · 1 note");
    h.studio.beat = 3.;
    h.tick(vec![Event::Paste(text.clone())]);
    let notes = &h.studio.project.tracks[0].clips[0].notes;
    assert_eq!((notes[2].pitch, notes[2].start), (64, 3.));
    h.studio.beat = 40.;
    h.studio.note = Some(1);
    h.studio.notes_selected = [1].into();
    h.tick(vec![Event::Paste(text)]);
    let notes = &h.studio.project.tracks[0].clips[0].notes;
    assert_eq!((notes[3].pitch, notes[3].start), (64, 2.));
}

#[test]
fn a_text_field_keeps_the_clipboard_to_itself() {
    let mut h = Harness::lyrics();
    h.click("Lyric");
    h.tick(vec![]);
    h.tick(vec![Event::Paste("moon".into())]);
    assert_eq!(h.studio.project.cues[0].text, "moon");
}

#[test]
fn a_recording_pasted_into_another_song_comes_along() {
    let mut h = Harness::sketch();
    let sample = crate::files::Sample::from_frames(vec![[0.1; 2]; 4800], 48000).unwrap();
    crate::files::add_sample(&mut h.studio.project, "Take", sample.clone(), 0.).unwrap();
    h.studio.select(2, Some(0));
    let text = Harness::copied(&h.tick(vec![Event::Copy])).unwrap();
    let mut other = Project::demo();
    other.tracks.truncate(1);
    other.tracks[0].sound = Sound::Audio;
    other.tracks[0].clips.clear();
    other.samples.clear();
    h.studio.reset(other, None);
    h.studio.dock = Dock::Editor;
    h.studio.show_track(0);
    h.tick(vec![Event::Paste(text)]);
    let p = &h.studio.project;
    assert_eq!(p.tracks[0].clips[0].sample, Some(0));
    assert!(std::sync::Arc::ptr_eq(&p.samples[0], &sample));
}
