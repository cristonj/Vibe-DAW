//! Transport, player synchronization and isolated note previews.

use super::*;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Set when a note preview found no output device.
static NO_OUTPUT: AtomicBool = AtomicBool::new(false);

impl Studio {
    pub(super) fn sync(&self) {
        if let Some(player) = &self.player {
            if self.auditioning
                && let Some(p) = self.producer.preview()
            {
                let mut p = p.clone();
                p.repeat = false;
                player.update(&p, self.beat, self.playing)
            } else {
                player.update(self.compared_song(), self.beat, self.playing)
            }
        }
    }
    pub fn cursor_beat(&self) -> f32 {
        self.scrubbing.unwrap_or(self.beat)
    }
    pub fn seek(&mut self, beat: f32) {
        self.scrubbing = None;
        self.beat = beat.clamp(0., MAX_BEATS);
        if self.playing
            && let Some(player) = &self.player
        {
            if self.auditioning
                && let Some(p) = self.producer.preview()
            {
                let mut song = p.clone();
                song.repeat = false;
                player.refresh(&song, self.beat, true);
            } else {
                player.refresh(self.compared_song(), self.beat, true);
            }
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
        if self.playing || self.auditioning {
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
    pub fn preview_changes(&mut self, listen: bool) {
        if listen {
            self.open_player();
            if self.player.is_none() {
                return;
            }
            self.beat = self.producer.first_change(&self.project).unwrap_or(
                if self.beat < self.project.beats() {
                    self.beat
                } else {
                    0.
                },
            );
        }
        self.auditioning = listen;
        self.playing = listen;
        self.sync();
    }
    pub(super) fn play(&mut self) {
        self.open_player();
        if self.player.is_none() {
            return;
        }
        if !self.playing && self.beat >= self.project.beats() && !self.auditioning {
            self.beat = if self.project.repeat {
                self.project.loop_start
            } else {
                0.
            }
        }
        self.playing = !self.playing;
        if !self.playing
            && self
                .project
                .meter
                .bar_start(self.project.meter.bar_at(self.beat))
                == self.beat
        {
            self.ghost.arrange(self.beat, None, true);
        }
        self.peak = 0.;
        self.sync();
    }
    pub(super) fn stop(&mut self) {
        self.auditioning = false;
        self.playing = false;
        self.levels.fill(0.);
        self.peak = 0.;
        self.seek(if self.project.repeat {
            self.project.loop_start
        } else {
            0.
        })
    }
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
