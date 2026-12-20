//! UI sounds go to the monitor after rendering. They never change a song.
use super::*;
use crate::audio::Feedback;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct SoundSettings {
    pub enabled: bool,
    pub volume: u8,
    pub during_playback: bool,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            volume: 42,
            during_playback: false,
        }
    }
}

impl SoundSettings {
    fn volume(self, playing: bool) -> Option<f32> {
        (self.enabled && self.volume > 0 && (!playing || self.during_playback))
            .then_some(self.volume.min(100) as f32 / 100.)
    }
}

#[derive(Default)]
pub(super) struct Sounds {
    pub(super) open: bool,
    last_tick: Option<Instant>,
    retry_at: Option<Instant>,
}

fn event_id() -> Id {
    Id::new("vibe_control_sound")
}

fn emit(ctx: &Context, sound: Feedback) {
    ctx.data_mut(|d| d.insert_temp(event_id(), Some(sound)));
}

pub(crate) fn press_sound(ctx: &Context) {
    emit(ctx, Feedback::Press);
}

pub(crate) fn toggle_sound(ctx: &Context, active: bool) {
    emit(
        ctx,
        if active {
            Feedback::SwitchOn
        } else {
            Feedback::SwitchOff
        },
    );
}

pub(crate) fn dial_sound(hit: &Response, before: f32, after: f32) {
    // Quantize the sound only. Continuous edits retain their original precision.
    if before != after {
        if hit.double_clicked() {
            emit(&hit.ctx, Feedback::Press);
        } else if detent(before, after) {
            emit(&hit.ctx, Feedback::Tick);
        }
    }
}

fn detent(before: f32, after: f32) -> bool {
    (before * 24.).round() != (after * 24.).round()
}

impl Studio {
    pub(super) fn sound_controls(&mut self, ctx: &Context) {
        if !self.sounds.open {
            return;
        }
        let mut open = true;
        studio_window(ctx, "Control sounds", &mut open, 292., |ui| {
            self.sound_options(ui)
        });
        self.sounds.open = open;
    }

    pub(super) fn sound_options(&mut self, ui: &mut Ui) {
        let mut prefs = self.producer.sound_settings();
        let before = prefs;
        ui.add(switch(&mut prefs.enabled, "Clicks and dial ticks", VIOLET));
        ui.add_enabled_ui(prefs.enabled, |ui| {
            ui.horizontal(|ui| {
                ui.label("Volume");
                let mut level = prefs.volume.min(100) as f32 / 100.;
                velocity_slider(ui, &mut level, VIOLET);
                prefs.volume = (level * 100.).round() as u8;
                ui.label(format!("{}%", prefs.volume));
            });
            ui.add(switch(
                &mut prefs.during_playback,
                "Also during playback",
                VIOLET,
            ));
        });
        ui.add_space(5.);
        label(ui, "Clicks stay out of exports and audio sent to Producer.");
        let can_test = prefs.volume(self.playing || self.auditioning).is_some();
        if ui
            .add_enabled(can_test, InkButton::new("Test click"))
            .on_disabled_hover_text(
                "Enable sounds and raise the volume. Stop playback to test if muted while playing.",
            )
            .clicked()
        {
            emit(ui.ctx(), Feedback::Press);
        }
        if prefs != before {
            self.producer.set_sound_settings(prefs);
        }
    }

    pub(super) fn play_control_sound(&mut self, ctx: &Context) {
        let Some(sound) = ctx
            .data_mut(|d| d.remove_temp::<Option<Feedback>>(event_id()))
            .flatten()
        else {
            return;
        };
        let config = self.producer.sound_settings();
        let Some(volume) = config.volume(self.playing || self.auditioning) else {
            return;
        };
        if cfg!(test) || self.capture.is_some() {
            return;
        }
        let now = Instant::now();
        if matches!(sound, Feedback::Tick) {
            if self
                .sounds
                .last_tick
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(38))
            {
                return;
            }
            self.sounds.last_tick = Some(now);
        }
        // Reuse the sole playback stream. A disconnected device must never
        // block editing with repeated open attempts or a modal error.
        if self.player.is_none() {
            if self.sounds.retry_at.is_some_and(|t| t > now) {
                return;
            }
            let Ok(player) = audio::Player::open() else {
                self.sounds.retry_at = Some(now + Duration::from_secs(10));
                self.status = "Control sounds unavailable. Check your audio output.".into();
                return;
            };
            self.player = Some(player);
        }
        if let Some(player) = &self.player {
            player.feedback(sound, volume);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_sounds_are_quiet_while_playing_by_default() {
        let mut cfg = SoundSettings::default();
        assert_eq!(cfg.volume(true), None);
        assert_eq!(cfg.volume(false), Some(0.42));
        cfg.during_playback = true;
        cfg.volume = 255;
        assert_eq!(cfg.volume(true), Some(1.));
        cfg.enabled = false;
        assert_eq!(cfg.volume(false), None);
        cfg.enabled = true;
        cfg.volume = 0;
        assert_eq!(cfg.volume(true), None);
        assert!(detent(0.50, 0.55));
        assert!(!detent(0.50, 0.501));
    }
}
