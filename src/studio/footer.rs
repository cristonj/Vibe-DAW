//! Status messages, transport readouts and master levels.

use super::*;

/// Minutes, seconds and tenths from the start of the song.
pub(super) fn time_text(clock: &crate::model::Clock, beat: f32) -> String {
    let ms = (clock.seconds(beat as f64) * 1_000.).round() as u64;
    let (minutes, seconds) = (ms / 60_000, ms / 1_000 % 60);
    format!("{minutes}:{seconds:02}.{}", ms / 100 % 10)
}

/// What can be done about the message in the footer.
#[derive(Clone, Copy, PartialEq)]
enum Tail {
    Cancel,
    Show,
    Dismiss,
}
impl Tail {
    fn label(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::Show => "Show in folder",
            Self::Dismiss => "Dismiss",
        }
    }
}

impl Studio {
    pub(super) fn show_footer(&mut self, ctx: &Context) -> bool {
        // A message is taken once, so the same words can be shown again later.
        if !self.status.is_empty() {
            self.last_status = std::mem::take(&mut self.status);
            self.exports.announced();
            // Leave time to go and look at a finished export.
            let seconds = if self.exports.done.is_some() { 20 } else { 5 };
            self.status_until = Some(std::time::Instant::now() + Duration::from_secs(seconds));
        }
        if let Some(deadline) = self.status_until {
            if let Some(wait) = deadline.checked_duration_since(std::time::Instant::now()) {
                ctx.request_repaint_after(wait);
            } else {
                self.status_until = None;
                self.exports.done = None;
            }
        }
        self.status_until.is_some()
            || self.projects.saving()
            || self.file_job.is_some()
            || self.exports.busy()
            || self.failure.is_some()
            || self.playing
            || !self.project.tracks.is_empty()
    }
    /// Drop the message on screen, too.
    pub(super) fn clear_status(&mut self) {
        self.status.clear();
        self.last_status.clear();
        self.status_until = None;
    }
    pub(super) fn footer(&mut self, ui: &mut Ui) {
        fn readout(
            ui: &mut Ui,
            value: String,
            font: FontId,
            color: Color32,
            width: Option<f32>,
        ) -> Response {
            let mut job = text::LayoutJob::simple_singleline(value, font, color);
            if let Some(w) = width {
                job.wrap = text::TextWrapping::truncate_at_width(w);
            }
            let g = ui.painter().layout_job(job);
            let (r, hit) =
                ui.allocate_exact_size(vec2(width.unwrap_or(g.size().x), 20.), Sense::hover());
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), g.text()));
            if g.mesh_bounds.is_positive() {
                let (at, align) = if width.is_some() && ui.layout().prefer_right_to_left() {
                    (r.right_center(), Align::Max)
                } else if width.is_some() {
                    (r.left_center(), Align::Min)
                } else {
                    (r.center(), Align::Center)
                };
                ui.painter().galley(ink_origin(&g, at, align), g, color);
            }
            hit
        }
        let mono = digits(12.);
        let body = FontId::proportional(12.);
        let clock = self.project.clock();
        let duration = move |beat: f32| time_text(&clock, beat);
        ui.horizontal_centered(|ui| {
            // Keep the times apart from the slash, so each keeps its own color.
            let clock = if self.playing { MINT } else { FG };
            ui.spacing_mut().item_spacing.x = 6.;
            readout(
                ui,
                duration(self.scrubbing.unwrap_or(self.beat)),
                mono.clone(),
                clock,
                None,
            );
            readout(ui, "/".into(), mono.clone(), DIM, None);
            readout(ui, duration(self.project.beats()), mono.clone(), DIM, None);
            ui.spacing_mut().item_spacing.x = 10.;
            ui.separator();
            // The toolbar already says whether the file is saved. This adds what it
            // leaves out: where the song is shared, or that nothing saves it.
            let state = if self.projects.saving() {
                if self.projects.direct() {
                    "Syncing to PC…"
                } else {
                    "Saving to cloud…"
                }
            } else if self.projects.awaiting_link() || self.projects.blocked() {
                "Local · Sync paused"
            } else if self.path.is_none()
                && !self.projects.linked()
                && !self.autosaving()
                && self.capture.is_none()
            {
                "Unsaved project"
            } else if self.dirty && !self.autosaving() {
                "Unsaved changes"
            } else if self.projects.linked() {
                if self.projects.direct() {
                    "Synced to PC"
                } else {
                    "Saved to cloud"
                }
            } else {
                ""
            };
            if !state.is_empty() {
                let ink = if self.dirty { AMBER } else { DIM };
                readout(ui, state.into(), body.clone(), ink, None);
                ui.separator();
            }
            let mut tail = None;
            let text = if let Some(job) = &self.file_job {
                job.label.to_owned()
            } else if let Some(export) = self.exports.text() {
                tail = Some(Tail::Cancel);
                export
            } else if let Some((track, slot)) = self.project.tracks.iter().find_map(|track| {
                track
                    .inserts
                    .iter()
                    .find(|s| !s.bypass && s.failed())
                    .map(|s| (track, s))
            }) {
                format!(
                    "{} muted · Check {} in Mixer → VST 3",
                    track.name, slot.name
                )
            } else if self.status_until.is_some() {
                tail = self.exports.done.is_some().then_some(Tail::Show);
                self.last_status.clone()
            } else if let Some(failure) = &self.failure {
                tail = Some(Tail::Dismiss);
                failure.lines().collect::<Vec<_>>().join(" ")
            } else if let Some(t) = self.project.tracks.get(self.track) {
                if let Some(c) = self.clip.and_then(|i| t.clips.get(i)) {
                    format!(
                        "{}   /   {}   ·   {:.2} bars",
                        t.name,
                        c.name,
                        self.project.meter.bars_between(c.start, c.end())
                    )
                } else {
                    format!("{}   ·   {}", t.name, units::count(t.clips.len(), "clip"))
                }
            } else {
                String::new()
            };
            let missed = if self.playing {
                self.player.as_ref().map_or(0, |p| p.missed_frames())
            } else {
                0
            };
            let update = matches!(
                self.updates.app(),
                crate::updates::AppUpdate::Available(_)
                    | crate::updates::AppUpdate::Downloading(..)
                    | crate::updates::AppUpdate::Ready(_)
            );
            let plugged = self.plugged.title().map(|n| {
                if n.chars().count() > 22 {
                    n.chars().take(21).chain(['…']).collect()
                } else {
                    n
                }
            });
            let reserved = if missed > 0 { 390. } else { 224. }
                + if self.volume_above {
                    0.
                } else {
                    loudness::WIDTH + 8.
                }
                + if update { 190. } else { 0. }
                + if tail.is_some() { 120. } else { 0. }
                + if plugged.is_some() { 170. } else { 0. };
            let available = (ui.available_width() - reserved).max(32.);
            let ink = if tail == Some(Tail::Dismiss) {
                AMBER
            } else {
                DIM
            };
            // A button follows its message closely.
            let width = if tail.is_some() {
                let g = ui.painter().layout_no_wrap(text.clone(), body.clone(), DIM);
                available.min(g.size().x.ceil() + 1.)
            } else {
                available
            };
            readout(ui, text.clone(), body.clone(), ink, Some(width)).on_hover_text(text);
            if let Some(tail) = tail
                && ui.ink_small_button(tail.label()).clicked()
            {
                match tail {
                    Tail::Cancel => self.exports.cancel(),
                    Tail::Dismiss => self.failure = None,
                    Tail::Show => {
                        if let Some(path) = self.exports.done.take()
                            && let Err(e) = super::exports::reveal(&path)
                        {
                            self.failure = Some(format!("Could not open the folder. {e}"));
                        }
                        self.status_until = None;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(90., 6.), Sense::hover());
                let db = crate::mixer::decibels(self.meters.master.level());
                let frac = ((db + 60.) / 60.).clamp(0., 1.);
                ui.painter().rect_filled(r, 2., RAISED);
                if frac > 0. {
                    ui.painter().rect_filled(
                        Rect::from_min_size(r.min, vec2(r.width() * frac, 6.)),
                        2.,
                        if db > -1. { AMBER } else { MINT },
                    );
                }
                let meter = if db > -60. {
                    format!("{}FS", units::db(db))
                } else {
                    "−∞ dBFS".into()
                };
                // Keep the update button anchored through silence and digit changes.
                readout(ui, meter, mono, DIM, Some(82.));
                if !self.volume_above {
                    let size = vec2(loudness::WIDTH, ui.available_height().max(16.));
                    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                    self.master_volume(ui, r);
                }
                if update {
                    ui.separator();
                    self.update_badge(ui);
                }
                if let Some(name) = &plugged {
                    ui.separator();
                    let lit = self.plugged.lit();
                    readout(
                        ui,
                        name.clone(),
                        body.clone(),
                        if lit { MINT } else { DIM },
                        None,
                    )
                    .on_hover_text("Connected. Play the selected instrument.");
                }
                if missed != 0 {
                    readout(ui, format!("{missed} missed frames"), body, AMBER, None)
                        .on_hover_text("Audio ran short during this playback.");
                }
            });
        });
    }
}

#[test]
fn messages_return_and_failures_stay_until_dismissed() {
    let ctx = Context::default();
    let mut s = Studio::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    let later = |s: &mut Studio| {
        s.status_until = Some(std::time::Instant::now() - Duration::from_secs(1));
        s.show_footer(&ctx);
        assert!(s.status_until.is_none());
    };
    s.failure = Some("Freezing track: The disk is full".into());
    for _ in 0..2 {
        s.status = "Nothing to split here".into();
        s.show_footer(&ctx);
        assert!(s.status_until.is_some());
        assert_eq!(s.last_status, "Nothing to split here");
        later(&mut s);
    }
    assert!(s.failure.is_some());
}
