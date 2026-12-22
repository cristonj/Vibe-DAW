//! Status messages, transport readouts and master levels.

use super::*;

impl Studio {
    pub(super) fn show_footer(&mut self, ctx: &Context) -> bool {
        if self.status != self.last_status {
            self.last_status.clone_from(&self.status);
            self.status_until = (!self.status.is_empty())
                .then(|| std::time::Instant::now() + Duration::from_secs(5));
        }
        if let Some(deadline) = self.status_until {
            if let Some(wait) = deadline.checked_duration_since(std::time::Instant::now()) {
                ctx.request_repaint_after(wait);
            } else {
                self.status_until = None;
            }
        }
        self.status_until.is_some()
            || self.projects.saving()
            || self.file_job.is_some()
            || self.exporting.is_some()
            || self.playing
            || !self.project.tracks.is_empty()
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
        let mono = FontId::monospace(12.);
        let body = FontId::proportional(12.);
        let clock = self.project.clock();
        let duration = move |beat: f32| {
            let ms = (clock.seconds(beat as f64) * 1_000.).round() as u64;
            format!(
                "{:02}:{:02}.{:01}",
                ms / 60000,
                ms / 1000 % 60,
                ms / 100 % 10
            )
        };
        ui.horizontal_centered(|ui| {
            // Align the slash independently. Its descender changes a combined run's bounds.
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
            let state = if self.projects.saving() {
                if self.projects.direct() {
                    "Syncing to PC…"
                } else {
                    "Saving to cloud…"
                }
            } else if self.projects.awaiting_link() || self.projects.blocked() {
                "Local · Sync paused"
            } else if self.dirty && self.autosaving() {
                "Saving…"
            } else if self.dirty {
                "Unsaved changes"
            } else if self.projects.linked() {
                if self.projects.direct() {
                    "Synced to PC"
                } else {
                    "Saved to cloud"
                }
            } else if self.path.is_some() {
                "Saved"
            } else if self.autosaving() || self.capture.is_some() {
                "Autosave on"
            } else {
                "Unsaved project"
            };
            readout(
                ui,
                state.into(),
                body.clone(),
                if self.dirty { AMBER } else { DIM },
                None,
            );
            ui.separator();
            let text = if let Some(job) = &self.file_job {
                job.label.to_owned()
            } else if self.exporting.is_some() {
                "Rendering WAV…".to_owned()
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
                self.status.clone()
            } else if let Some(t) = self.project.tracks.get(self.track) {
                if let Some(c) = self.clip.and_then(|i| t.clips.get(i)) {
                    format!(
                        "{}   /   {}   ·   {:.2} bars",
                        t.name,
                        c.name,
                        self.project.meter.bars_between(c.start, c.end())
                    )
                } else {
                    format!("{}   ·   {} clips", t.name, t.clips.len())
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
            let reserved = if missed > 0 { 390. } else { 224. } + if update { 190. } else { 0. };
            let available = (ui.available_width() - reserved).max(32.);
            readout(ui, text.clone(), body.clone(), DIM, Some(available)).on_hover_text(text);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(90., 6.), Sense::hover());
                let db = 20. * self.peak.max(0.000001).log10();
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
                    format!("{db:.1} dBFS")
                } else {
                    "— dBFS".into()
                };
                // Keep the update button anchored through silence and digit changes.
                readout(ui, meter, mono, DIM, Some(82.));
                if update {
                    ui.separator();
                    self.update_badge(ui);
                }
                if missed != 0 {
                    readout(ui, format!("{missed} missed frames"), body, AMBER, None)
                        .on_hover_text("Audio ran short during this playback.");
                }
            });
        });
    }
}
