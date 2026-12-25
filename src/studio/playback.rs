//! Transport, player synchronization and isolated note previews.

use super::*;
use crate::panel::{CardKey, Wish};

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Set when a note preview found no output device.
static NO_OUTPUT: AtomicBool = AtomicBool::new(false);

pub(crate) struct Section {
    ids: std::collections::HashSet<u64>,
    pub looping: bool,
    origin: f32,
    /// Plays for the panel of an audio tool, perhaps another version of the song.
    pub trial: bool,
    /// Plays one side of this comparison in a Producer reply.
    card: Option<CardKey>,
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
            card: None,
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
            card: None,
            version,
        });
    }
    /// Plays a comparison whose sound just became ready.
    pub(super) fn comparison_tick(&mut self, ctx: &Context) {
        if let Some((card, rendered)) = self.producer.listening.poll(ctx) {
            self.compare_by_ear(Wish::Play(card, rendered));
        }
    }
    pub(crate) fn can_prepare_comparison(&self) -> bool {
        !self.playing && !self.recording.open
    }
    /// The comparison that plays, and its beat.
    pub(crate) fn compared_card(&self) -> Option<(CardKey, f32)> {
        let card = self.section.as_ref()?.card?;
        self.playing.then_some((card, self.beat))
    }
    pub(crate) fn compare_by_ear(&mut self, wish: Wish) {
        match wish {
            Wish::Play(card, rendered) => {
                if self.recording.open {
                    self.status = "Finish recording first.".into();
                    return;
                }
                self.producer.listening.play(card, rendered);
                self.play_comparison(true);
            }
            Wish::Switch => self.play_comparison(false),
            Wish::Stop => {
                if self.compared_card().is_some() {
                    self.stop();
                }
            }
            Wish::GoTo(from, to) => {
                if self.compared_card().is_some() {
                    self.stop();
                }
                self.seek(from);
                self.selected_range = Some((from, to));
                self.reveal_beats(from, to);
            }
        }
    }
    /// Loops the chosen side. While it plays, the other side takes over at the
    /// same beat. The song itself is never touched.
    fn play_comparison(&mut self, start: bool) {
        let Some((card, song)) = self.producer.listening.song() else {
            return;
        };
        let clips = song.tracks.iter().flat_map(|t| &t.clips);
        let ids = clips.map(|c| c.id.0).collect();
        let version = Some(std::sync::Arc::new(song));
        if let Some(section) = self.section.as_mut().filter(|s| s.card == Some(card)) {
            (section.ids, section.version) = (ids, version);
            self.refresh_playback();
            return;
        }
        if !start {
            return;
        }
        self.stop_idea();
        self.producer.audition_end = None;
        let origin = self.section.as_ref().map_or(self.beat, |s| s.origin);
        self.listen_to(Section {
            ids,
            looping: true,
            origin,
            trial: false,
            card: Some(card),
            version,
        });
    }
    fn listen_to(&mut self, section: Section) {
        self.producer.listening.stop_pending();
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
        self.producer.listening.stop_pending();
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
        self.producer.listening.stop_pending();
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
fn a_comparison_switches_sides_in_place_and_leaves_the_song_alone() {
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(Context::default()));
    let before = s.project.clone();
    let card = (s.producer.id(), 0, 0);
    s.producer.listening.rehearse(card, &before, 4., 8.);
    // Nothing plays yet, so choosing a side starts nothing.
    s.compare_by_ear(Wish::Switch);
    assert!(s.section.is_none() && !s.playing);
    let (_, song) = s.producer.listening.song().unwrap();
    let first = song.samples[0].clone();
    s.section = Some(Section {
        ids: [song.tracks[0].clips[0].id.0].into(),
        looping: true,
        origin: 20.,
        trial: false,
        card: Some(card),
        version: Some(std::sync::Arc::new(song)),
    });
    s.playing = true;
    s.beat = 5.5;
    s.producer.listening.choose_after(card);
    s.compare_by_ear(Wish::Switch);
    assert_eq!(s.compared_card(), Some((card, 5.5)));
    let section = s.section.as_ref().unwrap();
    let heard = section.version.as_deref().unwrap();
    assert!(!std::sync::Arc::ptr_eq(&heard.samples[0], &first));
    let looped = section.song(heard).unwrap();
    assert_eq!((looped.loop_start, looped.loop_end), (4., 8.));
    s.compare_by_ear(Wish::Stop);
    assert!(!s.playing && s.compared_card().is_none());
    assert_eq!(s.beat, 20.);
    s.compare_by_ear(Wish::GoTo(8., 16.));
    assert_eq!((s.beat, s.selected_range), (8., Some((8., 16.))));
    assert!(s.project == before && !s.history.can_undo());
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
        card: None,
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
