//! Transport, player synchronization and isolated note previews.

use super::*;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Set when a note preview found no output device.
static NO_OUTPUT: AtomicBool = AtomicBool::new(false);

pub(crate) struct Section {
    ids: std::collections::HashSet<u64>,
    pub looping: bool,
    origin: f32,
}
impl Section {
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
        };
        let Some(song) = section.song(&self.project) else {
            return;
        };
        self.open_player();
        let Some(player) = &self.player else { return };
        self.scrubbing = None;
        self.playing = true;
        self.beat = song.loop_start;
        let end = song.loop_end;
        player.start_song(song, self.beat, true, Some(end));
        self.section = Some(section);
    }
    pub(super) fn refresh_playback(&mut self) {
        if !self.playing {
            return;
        }
        if let Some(section) = &self.section {
            let Some(song) = section.song(&self.project) else {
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
    pub fn audition_note(&mut self, pitch: u8, velocity: f32) {
        if self.playing {
            return;
        }
        // A note preview is incidental. Without an output device, say so in
        // the footer instead of interrupting the edit with a dialog.
        // Interface tests never need sound and must not depend on the
        // build machine's audio devices.
        if cfg!(test) {
            return;
        }
        if self.player.is_none() {
            // Retry the device only after playback asks for it again, so a
            // missing output does not cost a device probe on every click.
            if NO_OUTPUT.load(Relaxed) {
                return;
            }
            match audio::Player::open() {
                Ok(p) => self.player = Some(p),
                Err(_) => {
                    NO_OUTPUT.store(true, Relaxed);
                    self.status = "No audio output · Note previews are silent".into();
                    return;
                }
            }
        }
        if let Some(player) = &self.player
            && let Some(source) = self.project.tracks.get(self.track)
        {
            player.update(
                &Self::note_preview(source, pitch, velocity, self.project.master_db),
                0.,
                true,
            )
        }
    }
    fn note_preview(source: &Track, pitch: u8, velocity: f32, master_db: f32) -> Project {
        let mut t = Track::new("", source.sound);
        t.inserts = source.inserts.clone();
        t.cutoff = source.cutoff;
        t.drive = source.drive;
        t.volume_db = source.volume_db;
        t.pan = source.pan;
        let mut c = Clip::new("", 0., 1.);
        c.add(pitch, 0., 0.65, velocity);
        t.clips.push(c);
        Project {
            tracks: vec![t],
            bpm: 120.,
            master_db,
            ..Project::default()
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
        self.peak = 0.;
        self.sync();
    }
    /// Return to where playback started. Once there, go to bar 1.
    pub(super) fn stop(&mut self) {
        let again = !self.playing && self.beat == self.play_origin;
        self.playing = false;
        self.levels.fill(0.);
        self.peak = 0.;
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
#[test]
fn note_preview_preserves_ghost_and_accent_velocities() {
    let kit = Track::new("Kit", Sound::Drums);
    let peak = |velocity| {
        let p = Studio::note_preview(&kit, 38, velocity, 0.);
        let mut r = audio::Renderer::new(&p, 48000, false);
        (0..5000)
            .map(|_| r.next().unwrap()[0].abs())
            .fold(0_f32, f32::max)
    };
    let ghost = peak(0.22);
    assert!(ghost > 0. && peak(0.9) > 3.5 * ghost);
}
