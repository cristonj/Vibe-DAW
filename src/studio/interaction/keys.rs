//! Keyboard commands and the places that show their keys.

use super::*;
use crate::studio::shortcuts::Command;

impl Harness {
    fn press(&mut self, key: Key, modifiers: Modifiers) -> FullOutput {
        self.tick(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.tick(vec![])
    }
}

#[test]
fn a_changed_key_shows_wherever_the_command_does() {
    let mut h = Harness::new(1440., 1.);
    h.studio.reset(Project::demo(), None);
    h.studio
        .rebind(Command::Duplicate, Key::J, Modifiers::COMMAND);
    h.studio.rebind(Command::Undo, Key::U, Modifiers::COMMAND);
    let keys = h.studio.key_hint(Command::Duplicate);
    assert!(keys.ends_with("+J"), "{keys}");
    let tip = Command::Duplicate.tip("Duplicate clip", &h.studio.producer);
    assert_eq!(tip, format!("Duplicate clip · {keys}"));
    let clips = h.studio.project.tracks[0].clips.len();
    h.studio.project.tracks[0].clips.truncate(1);
    h.studio.select(0, Some(0));
    h.press(Key::D, Modifiers::COMMAND);
    assert_eq!(h.studio.project.tracks[0].clips.len(), 1);
    h.press(Key::J, Modifiers::COMMAND);
    assert_eq!(h.studio.project.tracks[0].clips.len(), 2, "had {clips}");
    assert!(
        h.studio.last_status.contains("+U"),
        "{}",
        h.studio.last_status
    );
}

#[test]
fn a_chosen_key_wins_over_a_default() {
    let mut h = Harness::new(1440., 1.);
    h.studio.rebind(Command::Follow, Key::M, Modifiers::NONE);
    let follow = h.studio.follow;
    h.press(Key::M, Modifiers::NONE);
    assert_ne!(h.studio.follow, follow);
    assert!(!h.studio.project.tracks[0].mute);
    assert_eq!(h.studio.key_hint(Command::Mute), "");
}

#[test]
fn plain_letters_type_and_file_commands_still_work_in_a_lyric() {
    let mut h = Harness::lyrics();
    h.click("Lyric");
    h.tick(vec![]);
    let before = h.studio.project.clone();
    for key in [Key::M, Key::C, Key::R, Key::L] {
        h.press(key, Modifiers::NONE);
    }
    h.press(Key::D, Modifiers::COMMAND);
    assert!(h.studio.project == before);
    assert!(!h.studio.recording.open && !h.studio.prompt.open);
    let sidebar = h.studio.workspace.browser;
    let (key, held) = Command::History.default_keys();
    h.press(key, held);
    assert!(h.studio.history.versions.open);
    assert_eq!(h.studio.workspace.browser, sidebar);
}

#[test]
fn playback_keys_work_behind_settings() {
    let mut h = Harness::new(1440., 1.);
    h.studio.settings_open = true;
    h.tick(vec![]);
    let repeat = h.studio.project.repeat;
    h.press(Key::C, Modifiers::NONE);
    assert_ne!(h.studio.project.repeat, repeat);
    let mute = h.studio.project.tracks[0].mute;
    h.press(Key::M, Modifiers::NONE);
    assert_eq!(h.studio.project.tracks[0].mute, mute);
}

#[test]
fn track_bar_dock_and_zoom_keys() {
    let mut h = Harness::new(1440., 1.);
    h.studio.reset(Project::demo(), None);
    h.tick(vec![]);
    h.studio.show_track(0);
    h.press(Key::M, Modifiers::NONE);
    assert!(h.studio.project.tracks[0].mute);
    h.press(Key::S, Modifiers::SHIFT);
    assert!(h.studio.project.tracks[0].solo);
    h.studio.beat = 0.;
    h.press(Key::PageDown, Modifiers::NONE);
    assert_eq!(h.studio.beat, h.studio.project.meter.bar_start(2));
    h.press(Key::PageUp, Modifiers::NONE);
    assert_eq!(h.studio.beat, 0.);
    for (key, dock) in [
        (Key::Num3, Dock::Mixer),
        (Key::Num4, Dock::Automation),
        (Key::Num1, Dock::Editor),
    ] {
        h.press(key, Modifiers::ALT);
        assert!(h.studio.dock == dock);
    }
    let (zoom, scale) = (h.studio.zoom, h.ctx.zoom_factor());
    h.press(Key::Equals, Modifiers::COMMAND);
    assert!(h.studio.zoom > zoom);
    h.press(Key::Minus, Modifiers::COMMAND);
    h.press(Key::Num0, Modifiers::COMMAND);
    assert_eq!(h.studio.zoom, 1.);
    assert_eq!(h.ctx.zoom_factor(), scale, "the interface keeps its size");
}
