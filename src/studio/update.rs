//! Poll background work, draw each frame and schedule viewport captures.

use super::*;
use crate::producer::places::Place;

const MENU_FRAME: u32 = 2;
const SCREENSHOT_FRAME: u32 = 8;

/// Where the music is now, for everything that moves with it. The sound card
/// reports in blocks and at uneven moments. Frames need a steady pace.
#[derive(Default)]
pub(super) struct Playhead(Option<f64>);
impl Playhead {
    /// `heard` is the latest estimate and `dt` the time since the last frame,
    /// both in seconds.
    fn follow(&mut self, heard: f64, dt: f64) -> f64 {
        const JUMP: f64 = 0.05;
        const SETTLE: f64 = 0.4;
        let now = self
            .0
            .map(|last| last + dt)
            .filter(|now| (heard - now).abs() < JUMP)
            .map_or(heard, |now| {
                let target = now + (heard - now) * (1. - (-dt / SETTLE).exp());
                target.max(self.0.unwrap_or(0.))
            });
        self.0 = Some(now);
        now
    }
}

impl Studio {
    fn poll(&mut self, ctx: &Context) {
        #[cfg(windows)]
        self.pin.poll(ctx, &mut self.status);
        self.poll_files(ctx);
        if let Some(why) = self.updates.trouble() {
            self.error = Some(why);
        }
        if let Some(err) =
            ctx.data_mut(|d| d.remove_temp::<String>(Id::new("settings launch error")))
        {
            self.error = Some(format!("Could not open the settings item. {err}"));
        }
        self.poll_projects(ctx);
        self.history.versions.bind(ctx, self.path.as_deref());
        self.glow.tick(ctx);
        self.plugged_tick(ctx);
        self.thread_tick(ctx);
        let ready = self.file_job.is_none()
            && !self.recording.open
            && self.pending.is_none()
            && !self.projects.saving()
            && !ctx.input(|i| i.pointer.primary_down());
        match self.history.versions.poll(ctx, ready) {
            Ok(Some(p)) => {
                let applied = self.history.versions.applied.take();
                if applied.is_none() {
                    self.history
                        .versions
                        .edit(&self.project, &p, Some("restore"));
                }
                self.history.versions.compare = None;
                self.history.versions.listening = false;
                let discarded = self.history.versions.discarded.take();
                let place = self.focused();
                let mut focus = self.editor_selection();
                if let Some((old, _)) = &applied
                    && old != &self.history.versions.status.current
                {
                    focus.version = Some(old.clone());
                }
                self.history
                    .record(std::mem::replace(&mut self.project, p), focus, false);
                if let Some(turn) = discarded {
                    self.history.mark_discard(turn);
                    self.refocus(place);
                } else {
                    self.select(0, None);
                }
                self.changed();
                self.status = applied
                    .map(|(_, msg)| msg)
                    .unwrap_or_else(|| self.undo_note("Restored checkpoint"))
            }
            Err(e) => self.status = format!("History · {e:#}"),
            Ok(None) => {
                if let Some(msg) = self.history.versions.git_notice.take() {
                    self.status = msg;
                }
            }
        }
        if !self.playing {
            self.meters.stop();
            self.playhead = Playhead::default();
        }
        self.poll_export(ctx);
        self.tell_metronome();
        if self.playing
            && let Some(p) = &self.player
        {
            let (beat, ended, failed) = p.status();
            let dt = f64::from(ctx.input(|i| i.unstable_dt).clamp(0., 0.25));
            let song = &self.project;
            let heard = p.audible_position().map_or(beat, |(beat, elapsed)| {
                let clock = song.clock();
                let heard = clock.seconds(f64::from(beat)) + elapsed;
                let now = clock.beat(self.playhead.follow(heard, dt)) as f32;
                // The sound turns back at the end of a loop, and so does this.
                if song.repeat && beat < song.loop_end {
                    now.min(song.loop_end)
                } else {
                    now
                }
            });
            // A count-in before bar 1 has nowhere to show the playhead.
            self.beat = heard.max(0.);
            let ids = song.tracks.iter().map(|t| t.id.0);
            self.meters.hear(ids, &p.take_levels(), dt as f32);
            // Measuring costs a transform per frame. Skip it while nothing shows it.
            let effects = &self.floating.effects;
            let followed = effects.open.then(|| effects.track(song)).flatten();
            if followed.is_some() || self.floating.master.open {
                p.listen(&mut self.heard, followed);
            }
            if failed {
                self.player = None;
                self.stop();
                self.error = Some("Audio device disconnected. Press Play to reconnect.".into())
            } else if ended {
                self.stop()
            }
            ctx.request_repaint();
        }
    }
    pub(crate) fn capture_target(&self, name: &str) -> bool {
        self.capture.is_some()
            && self.frames == MENU_FRAME
            && std::env::var("VIBE_MENU").as_deref() == Ok(name)
    }
    /// A picture waits for work that takes a moment.
    pub(crate) fn capturing(&self) -> bool {
        self.capture.is_some()
    }
    fn capture(&mut self, ctx: &Context) {
        let Some(path) = self.capture.clone() else {
            return;
        };
        // Only a live viewport has the native device scale. Keep the OS setting untouched.
        if self.frames == 0
            && let Ok(scale) = std::env::var("VIBE_CAPTURE_SCALE")
            && let Ok(scale) = scale.parse::<f32>()
            && (0.75..=3.).contains(&scale)
        {
            ctx.set_pixels_per_point(scale);
        }
        ctx.request_repaint();
        if self.frames + 1 == SCREENSHOT_FRAME && !self.guide_ready(ctx) {
            return;
        }
        self.frames += 1;
        if self.frames == SCREENSHOT_FRAME {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
        }
        ctx.input(|i| {
            for event in &i.events {
                if let Event::Screenshot { image, .. } = event {
                    let rgba: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                    image::save_buffer(
                        &path,
                        &rgba,
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .expect("save screenshot");
                    self.closing = true;
                }
            }
        });
    }
}
/// A Mac has one button on its trackpad, and Control makes it the other one.
fn control_click(held: &mut bool, raw: &mut RawInput) {
    for mut event in std::mem::take(&mut raw.events) {
        if let Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        } = &mut event
            && *button == PointerButton::Primary
        {
            // Control may come up before the button does, and a press may never
            // see its release.
            if *pressed {
                if *held {
                    raw.events.push(Event::PointerButton {
                        pos: *pos,
                        button: PointerButton::Secondary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    });
                }
                *held = modifiers.ctrl;
            }
            if *held {
                *held = *pressed;
                *button = PointerButton::Secondary;
                modifiers.ctrl = false;
            }
        }
        raw.events.push(event);
    }
}
#[test]
fn control_click_is_a_right_click_until_it_is_let_go() {
    let press = |pressed, modifiers| Event::PointerButton {
        pos: pos2(1., 1.),
        button: PointerButton::Primary,
        pressed,
        modifiers,
    };
    let (mut held, mut seen) = (false, vec![]);
    for (pressed, modifiers) in [
        (true, Modifiers::CTRL),
        (false, Modifiers::NONE),
        (true, Modifiers::NONE),
        (false, Modifiers::CTRL),
        // The release went to another window.
        (true, Modifiers::CTRL),
        (true, Modifiers::NONE),
        (false, Modifiers::NONE),
    ] {
        let mut raw = RawInput {
            events: vec![press(pressed, modifiers)],
            ..Default::default()
        };
        control_click(&mut held, &mut raw);
        for event in raw.events {
            if let Event::PointerButton {
                button, pressed, ..
            } = event
            {
                seen.push((button, pressed));
            }
        }
    }
    use PointerButton::{Primary, Secondary};
    let first = [Secondary, Secondary, Primary, Primary];
    assert!(seen[..4].iter().map(|s| s.0).eq(first));
    let then = [
        (Secondary, true),
        (Secondary, false),
        (Primary, true),
        (Primary, false),
    ];
    assert_eq!(seen[4..], then);
}
impl eframe::App for Studio {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.window.save(storage);
    }

    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) {
        if cfg!(target_os = "macos") {
            control_click(&mut self.control_click, raw);
            self.option_text(ctx, raw);
        }
        #[cfg(target_os = "linux")]
        {
            caption::let_go(ctx, raw);
            caption::grab_edges(ctx, raw);
        }
        self.guide.send(raw);
        self.autoscroll.input(raw);
        if !raw.hovered_files.is_empty() || !raw.dropped_files.is_empty() {
            // Files on their way in say nothing about where they are.
            #[cfg(windows)]
            if let Some(at) = windows_frame::pointer(ctx) {
                raw.events.push(Event::PointerMoved(at));
            }
            ctx.request_repaint();
        }
    }

    fn update(&mut self, ctx: &Context, native: &mut eframe::Frame) {
        self.autoscroll.paint(ctx);
        self.window.minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if self.capture.is_some() && std::env::var("VIBE_VIEW").as_deref() == Ok("loading") {
            CentralPanel::default()
                .frame(frame(BASE, 16, 16))
                .show(ctx, |ui| self.wordmark.loading(ui));
            self.capture(ctx);
            return;
        }
        if self.loading_workspace(ctx) {
            return;
        }
        self.poll(ctx);
        if self.capture.is_some() {
            self.showcase_meters();
        }
        self.comparison_tick(ctx);
        if !self.playing {
            self.producer.audition_end = None;
        }
        if self.producer.audition_end.is_some_and(|b| self.beat >= b) {
            self.stop();
            self.producer.audition_end = None;
        }
        if !self.recording.open && self.pending.is_none() && self.error.is_none() {
            for command in self.producer.take_commands() {
                if let Err(e) = self.producer_action(command) {
                    self.error = Some(e.to_string());
                    break;
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            if self.recording.open {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            } else if self.autosaving()
                || self.closing_work(true)
                || self.exports.busy()
                || self.file_job.is_some()
                || self.projects.saving()
            {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.queue(Action::Close)
            } else {
                self.closing = true
            }
        }
        let prefs = self.producer.studio_prefs();
        let auto_panels = prefs.auto_panels;
        // Screenshots set their own scale.
        if self.capture.is_none() && ctx.zoom_factor() != prefs.interface {
            ctx.set_zoom_factor(prefs.interface);
        }
        if self.capture.is_none() {
            let time = if prefs.calm || !motion_allowed() {
                0.
            } else {
                MOTION
            };
            if ctx.style().animation_time != time {
                ctx.style_mut(|s| s.animation_time = time);
            }
        }
        let dock = self.dock;
        let field = typing::field(ctx);
        let before = self.project.clone();
        let focus = self.editor_selection();
        // No hashing draft text on playback-only frames.
        ctx.data_mut(|d| d.insert_temp(Id::new("floating session"), self.workspace.id));
        let thread_stamp = (self.show_producer && ctx.input(|i| !i.events.is_empty()))
            .then(|| self.producer.stamp());
        self.guide_start(ctx);
        self.controllers_tick(ctx);
        self.ghost_keys(ctx);
        self.shortcuts(ctx);
        TopBottomPanel::top("header")
            .exact_height(60.)
            .frame(frame(PANEL, 14, 0))
            .show(ctx, |ui| {
                surface(
                    ui.painter(),
                    ui.max_rect().expand2(vec2(14., 0.)),
                    &[PANEL, PANEL.lerp_to_gamma(BASE, 0.45)],
                );
                self.guide
                    .area(Place::TopBar, ui.max_rect().expand2(vec2(14., 0.)));
                self.toolbar(ui)
            });
        self.project_strip(ctx);
        self.compare_strip(ctx);
        if self.show_footer(ctx) {
            TopBottomPanel::bottom("footer")
                .exact_height(31.)
                .frame(frame(BASE, 14, 2))
                .show(ctx, |ui| self.footer(ui));
        }
        if self.show_producer {
            let width = (ctx.screen_rect().width() * 0.247).clamp(288., 400.);
            let side = if self.producer_left {
                panel::Side::Left
            } else {
                panel::Side::Right
            };
            self.thread_sidebar(ctx, side);
            let place = if self.workspace.browser {
                Place::Threads
            } else {
                Place::Producer
            };
            SidePanel::new(side, "producer")
                .default_width(width)
                .width_range(288.0..=(ctx.screen_rect().width() - 698.).clamp(288., 670.))
                .resizable(true)
                .frame(frame(PANEL, 15, 12))
                .show(ctx, |ui| {
                    console_panel(ui, crate::panel::CONSOLE, PANEL);
                    // Only the divider owns this width. A wide message or menu must
                    // never feed its measurements back into the persisted panel size.
                    ui.set_width(ui.available_width());
                    let mut content =
                        ui.new_child(UiBuilder::new().id_salt(("session", self.workspace.id)));
                    let whole = ui.max_rect().expand2(crate::panel::CONSOLE);
                    self.guide.area(place, whole);
                    self.producer_ui(&mut content);
                });
        }
        self.after_threads(ctx, thread_stamp);
        self.browser(ctx);
        CentralPanel::default()
            .frame(frame(BASE, 0, 0))
            .show(ctx, |ui| {
                self.editor_panel(ui);
                if self.panes.editor_full && !self.panes.collapsed {
                    return;
                }
                CentralPanel::default()
                    .frame(frame(BASE, 10, 9))
                    .show_inside(ui, |ui| {
                        console_panel(ui, vec2(10., 9.), BASE);
                        ui.push_id(("arrangement", self.workspace.id), |ui| {
                            self.arrangement(ui)
                        });
                    });
            });
        if let Some(target) = self.scrubbing {
            if ctx.input(|i| !i.focused || i.key_pressed(Key::Escape)) {
                self.scrubbing = None;
            } else if ctx.input(|i| i.pointer.primary_released()) {
                self.seek(target);
            } else if !ctx.input(|i| i.pointer.primary_down()) {
                self.scrubbing = None;
            }
        }
        if !self.recording.open {
            self.plugin_ui(ctx);
            self.lyric_files(ctx);
        }
        self.score_window(ctx);
        history::show(ctx, self);
        self.palette_window(ctx);
        self.prompter_ui(ctx);
        self.recording_ui(ctx);
        self.poll_delay(ctx);
        if dock != self.dock || focus.primary.track != self.track || focus.primary.clip != self.clip
        {
            self.history.versions.flush()
        }
        // The right button erases notes, which is one stroke as well.
        let down = ctx.input(|i| {
            i.pointer.primary_down() || (self.eraser.is_some() && i.pointer.secondary_down())
        });
        let held = down || self.riding() || self.writing_pass();
        let field = field.filter(|&id| !held && typing::field(ctx) == Some(id));
        self.settle_folder(ctx);
        self.write_tick(&before, down);
        let changed = before != self.project;
        if changed {
            crate::edit::sync_links(&before, &mut self.project);
            match self.project.validate() {
                Ok(()) => {
                    files::compact(&mut self.project);
                    settle_colors(&before, &mut self.project);
                    self.history.versions.edit(&before, &self.project, None);
                    let held = self.group_typing(ctx, field) || held;
                    self.history.record(before, focus, held);
                    self.changed()
                }
                Err(e) => {
                    self.project = before;
                    self.repair_selection();
                    self.error = Some(e.to_string())
                }
            }
        }
        self.ghost_update(ctx, changed);
        self.history.versions.proposal = None;
        if !down {
            self.drag = None;
            self.note_drag = None;
            self.drum_stroke = None;
            self.sketch = None;
            self.eraser = None;
            if !self.riding() && field.is_none() {
                self.typing = None;
                self.history.finish()
            }
        }
        // The Producer has already taken what was dropped on its message box.
        self.poll_drops(ctx);
        #[cfg(target_os = "macos")]
        self.arriving.extend(mac_app::files());
        self.open_arriving(ctx);
        self.poll_picker(ctx, native);
        if self.pending.is_none()
            && self.error.is_none()
            && self.question.is_none()
            && !self.recording.open
            && let Some(a) = self.action.take()
        {
            if self.file_job.is_some() && !matches!(a, Action::Undo | Action::Redo) {
                self.dropped = None;
                self.error = Some("Wait for the current file operation to finish.".into())
            } else if self.projects.saving()
                && !matches!(a, Action::Undo | Action::Redo | Action::SaveAs)
            {
                if !self.projects.defer_during_autosave(a) {
                    self.dropped = None;
                    self.projects.show_pending_save();
                }
            } else if matches!(a, Action::Close) && self.exports.busy() {
                self.exports.leaving = true;
            } else if self.sync_before_switch(a) || self.wait_for_save(ctx, a) {
                // The worker will requeue this action after saving.
            } else if matches!(a, Action::Save)
                && self.autosaving()
                && !self.projects.linked()
                && !self.projects.awaiting_link()
            {
                self.status = "Saved on this device".into();
            } else if matches!(a, Action::Close | Action::CloseProject)
                && self.closing_work(matches!(a, Action::Close))
                && (!self.autosaving()
                    || (0..self.project_count()).any(|i| {
                        (matches!(a, Action::Close) || self.project_index() == i)
                            && self.project_at(i).1.has_work()
                    })
                    || (matches!(a, Action::CloseProject) && self.dirty))
            {
                if matches!(a, Action::Close) && !self.autosaving() {
                    self.prepare_close();
                }
                self.pending = Some(a);
            } else if let Err(e) = self.perform(a) {
                self.error = Some(e.to_string())
            }
        }
        if self.credits {
            studio_window(ctx, "Credits", &mut self.credits, 285., |ui| {
                ui.label(title(concat!("Vibe  ·  ", env!("CARGO_PKG_VERSION")), 18.));
                ui.label("Created by Criston Jackson");
                ui.separator();
                #[cfg(not(windows))]
                ui.hyperlink_to(
                    "Inter · SIL Open Font License",
                    "https://github.com/rsms/inter/blob/v4.1/LICENSE.txt",
                );
                ui.hyperlink_to("Shared Icons", "https://github.com/cristonj/shared-icons");
                ui.hyperlink_to(
                    "Source and licenses",
                    "https://github.com/cristonj/Vibe-DAW",
                );
            });
        }
        self.project_window(ctx);
        self.sound_controls(ctx);
        self.settings_window(ctx);
        if self.capture_target("github") {
            self.history.versions.github_open = true;
        }
        self.history.versions.github_window(ctx, &self.project);
        self.mix_window(ctx);
        self.store_prefs();
        self.dialogs(ctx);
        self.leave_export(ctx);
        self.guide_finish(ctx);
        self.sync_panel_defaults(auto_panels);
        self.play_control_sound(ctx);
        self.capture(ctx);
        if self.workspace.switched {
            self.workspace.switched = false;
            self.guide.clear();
            Popup::close_all(ctx);
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id)
                }
            });
            ctx.request_repaint();
        }
        if let Err(e) = self.autosave(ctx) {
            self.closing = false;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.error = Some(format!(
                "Automatic save failed. Your projects remain open. {e:#}"
            ));
        }
        if self.closing {
            self.flush_threads();
            ctx.send_viewport_cmd(ViewportCommand::Close)
        }
        #[cfg(target_os = "linux")]
        caption::show_edges(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_playhead_moves_evenly_between_audio_blocks() {
        // Blocks of 21 ms start up to 3 ms early or late. Frames come at 60 Hz.
        let mut playhead = Playhead::default();
        let mut last: Option<f64> = None;
        let mut widest = 0_f64;
        for frame in 0..600 {
            let now = f64::from(frame) / 60.;
            let block = (now / 0.0213).floor();
            let late = (block * 1.7).sin() * 0.003;
            let heard = now + late;
            let at = playhead.follow(heard, 1. / 60.);
            if let Some(last) = last
                && frame > 60
            {
                widest = widest.max((at - last - 1. / 60_f64).abs());
                assert!((at - now).abs() < 0.004, "it stays with the sound");
            }
            last = Some(at);
        }
        assert!(widest < 0.0003, "{widest}");
        // A click elsewhere in the song shows at once.
        assert_eq!(playhead.follow(42., 1. / 60.), 42.);
        // A dropped frame catches up without a stumble.
        assert!((playhead.follow(42.1, 0.1) - 42.1).abs() < 1e-6);
    }
}
