//! Transport, player synchronization and isolated note previews.

use super::*;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Set when a note preview found no output device.
static NO_OUTPUT: AtomicBool = AtomicBool::new(false);

pub(crate) struct Section {
    ids: std::collections::HashSet<u64>,
    pub looping: bool,
    origin: f32,
    /// Plays for the panel of an audio tool, perhaps another version of the song.
    pub trial: bool,
    version: Option<std::sync::Arc<Project>>,
}
impl Section {
    /// Clips that came to be beside the ones that play are heard as well.
    pub fn join(&mut self, clips: &[u64]) {
        if clips.iter().any(|id| self.ids.contains(id)) {
            self.ids.extend(clips);
        }
    }
    // Retain routing, automation and effects. Stable IDs survive track reordering.
    fn song(&self, source: &Project) -> Option<Project> {
        let mut song = source.clone();
        let mut start = MAX_BEATS;
        let mut end = 0_f32;
        for t in &mut song.tracks {
            t.clips.retain(|c| self.ids.contains(&c.id.0));
            for c in &t.clips {
                start = start.min(c.start);
                end = end.max(c.end());
            }
        }
        if end <= start {
            return None;
        }
        song.repeat = self.looping;
        song.loop_start = start;
        song.loop_end = end;
        Some(song)
    }
}
impl Studio {
    pub(crate) fn listen_selection(&mut self, looping: bool) {
        self.stop_idea();
        if self.section.as_ref().is_some_and(|s| s.looping == looping) {
            self.stop();
            return;
        }
        let Some(c) = self.selected() else {
            self.status = "Select a clip to listen".into();
            return;
        };
        let mut ids = std::collections::HashSet::from([c.id.0]);
        for &(i, j) in &self.clips_selected {
            if let Some(c) = self.project.tracks.get(i).and_then(|t| t.clips.get(j)) {
                ids.insert(c.id.0);
            }
        }
        let section = Section {
            ids,
            looping,
            origin: self.section.as_ref().map_or(self.beat, |s| s.origin),
            trial: false,
            version: None,
        };
        self.listen_to(section);
    }
    /// Loops these clips on their own, as they are in `version`. While it plays,
    /// another version takes over at the same place.
    pub(crate) fn listen_version(
        &mut self,
        ids: std::collections::HashSet<u64>,
        version: Option<std::sync::Arc<Project>>,
    ) {
        if let Some(section) = self.section.as_mut().filter(|s| s.trial) {
            (section.ids, section.version) = (ids, version);
            self.refresh_playback();
            return;
        }
        self.stop_idea();
        let origin = self.section.as_ref().map_or(self.beat, |s| s.origin);
        self.listen_to(Section {
            ids,
            looping: true,
            origin,
            trial: true,
            version,
        });
    }
    fn listen_to(&mut self, section: Section) {
        let source = section.version.as_deref().unwrap_or(&self.project);
        let Some(song) = section.song(source) else {
            return;
        };
        self.open_player();
        let Some(player) = &self.player else { return };
        self.scrubbing = None;
        self.playing = true;
        self.beat = song.loop_start;
        let end = song.loop_end;
        self.tell_metronome();
        player.start_song(song, self.beat, true, Some(end));
        self.section = Some(section);
    }
    pub(super) fn refresh_playback(&mut self) {
        if !self.playing {
            return;
        }
        if let Some(section) = &self.section {
            let source = section.version.as_deref().unwrap_or(&self.project);
            let Some(song) = section.song(source) else {
                self.stop();
                return;
            };
            let jump = self.beat < song.loop_start || self.beat >= song.loop_end;
            if jump {
                self.beat = song.loop_start;
            }
            let end = song.loop_end;
            if let Some(player) = &self.player {
                player.refresh_song(song, self.beat, jump, Some(end));
            }
        } else if let Some(player) = &self.player {
            // A sound being previewed plays along until it is dismissed.
            match self.library.with_guest(&self.project) {
                Some(song) => player.refresh(&song, self.beat, false),
                None => player.refresh(&self.project, self.beat, false),
            }
        }
    }
    pub(super) fn sync(&self) {
        if let Some(player) = &self.player {
            player.update(self.compared_song(), self.beat, self.playing)
        }
    }
    pub fn cursor_beat(&self) -> f32 {
        self.scrubbing.unwrap_or(self.beat)
    }
    pub fn seek(&mut self, beat: f32) {
        self.ghost.listen_origin = None;
        self.library.dismiss_guest();
        self.section = None;
        self.scrubbing = None;
        self.beat = beat.clamp(0., MAX_BEATS);
        self.play_origin = self.beat;
        if self.playing
            && let Some(player) = &self.player
        {
            player.refresh(self.compared_song(), self.beat, true);
        } else {
            self.sync()
        }
    }
    pub(super) fn open_player(&mut self) {
        NO_OUTPUT.store(false, Relaxed);
        if self.player.is_none() {
            match audio::Player::open() {
                Ok(p) => self.player = Some(p),
                Err(e) => {
                    self.error = Some(format!(
                        "Cannot play · {e}. Check your system audio output and try again."
                    ));
                }
            }
        }
    }
    /// Hear a written note on the selected track, playing or not.
    pub fn audition_note(&mut self, pitch: u8, velocity: f32) {
        // A preview is incidental. Without an output device, say so in the
        // footer instead of interrupting the edit with a dialog, and look for
        // one again only after playback asks, not on every click.
        if NO_OUTPUT.load(Relaxed) {
            return;
        }
        let heard = self.plugged.tap(&self.project, self.track, pitch, velocity);
        if heard.is_err() {
            NO_OUTPUT.store(true, Relaxed);
            self.status = "No audio output · Note previews are silent".into();
        }
    }
    pub(super) fn play(&mut self) {
        if self.section.is_some() || self.ghost.listen_origin.is_some() {
            self.stop();
            return;
        }
        self.open_player();
        if self.player.is_none() {
            return;
        }
        if !self.playing && self.beat >= self.project.beats() {
            self.beat = if self.project.repeat {
                self.project.loop_start
            } else {
                0.
            }
        }
        self.playing = !self.playing;
        if self.playing {
            self.play_origin = self.beat;
        }
        self.tell_metronome();
        self.sync();
    }
    /// Return to where playback started. Once there, go to bar 1.
    pub(crate) fn stop(&mut self) {
        let again = !self.playing && self.beat == self.play_origin;
        self.playing = false;
        self.meters.stop();
        let section = self.section.take();
        let original = self.ghost.listen_origin.take();
        self.seek(if let Some(origin) = original {
            origin
        } else if let Some(s) = section {
            s.origin
        } else if again {
            0.
        } else {
            self.play_origin
        })
    }
}
#[test]
fn stop_returns_to_the_start_of_playback_then_to_bar_one() {
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(Context::default()));
    s.project.repeat = true;
    let go = |s: &mut Studio, from: f32, to: f32| {
        s.seek(from);
        s.playing = true;
        s.beat = to;
    };
    go(&mut s, 40., 44.);
    s.stop();
    assert!(!s.playing);
    assert_eq!(s.beat, 40.);
    s.stop();
    assert_eq!(s.beat, 0.);
    go(&mut s, 40., 44.);
    s.seek(20.);
    s.beat = 23.;
    s.stop();
    assert_eq!(s.beat, 20.);
    // After a pause the first press still goes back.
    s.play_origin = 8.;
    s.stop();
    assert_eq!(s.beat, 8.);
    // A place chosen while stopped is not playback to return to.
    s.seek(30.);
    s.stop();
    assert_eq!(s.beat, 0.);
}
#[test]
fn selection_tracks_edits_without_changing_song_loop() {
    let mut p = Project::demo();
    let id = p.tracks[0].clips[0].id.0;
    let section = Section {
        ids: [id].into(),
        looping: true,
        origin: 3.,
        trial: false,
        version: None,
    };
    let before = (p.loop_start, p.loop_end, p.repeat);
    for beat in [4., 7.] {
        let c = &mut p.tracks[0].clips[0];
        c.start = beat;
        c.length = 2.;
        let preview = section.song(&p).unwrap();
        assert_eq!(
            (preview.loop_start, preview.loop_end, preview.repeat),
            (beat, beat + 2., true)
        );
        assert_eq!(
            preview.tracks.iter().map(|t| t.clips.len()).sum::<usize>(),
            1
        );
        assert_eq!(before, (p.loop_start, p.loop_end, p.repeat));
    }
    p.tracks[0].clips.remove(0);
    assert!(section.song(&p).is_none());
}
