//! Recording is modal so an incoming take keeps its exact project, tempo and
//! insertion point. Microphone access starts only on Check levels or Record.
mod input;
#[cfg(test)]
mod tests;

use super::*;
use input::{Capture, Input, Room, Route, Take};

type Scan = Receiver<Result<(Room, Vec<Input>)>>;
#[derive(Default)]
pub(super) struct Recorder {
    pub(super) open: bool,
    scan: Option<Scan>,
    inputs: Vec<Input>,
    selected: usize,
    preferred: Option<String>,
    route: Route,
    room: Room,
    start: f32,
    backing: bool,
    live: Option<Capture>,
    close_after: bool,
    confirm_discard: bool,
    peak: f32,
    clipped: bool,
    notice: Option<String>,
}

enum Command {
    Cancel,
    Scan,
    Check,
    Record,
    Stop,
    Discard,
}

impl Recorder {
    pub(super) fn example(&mut self) {
        self.open = true;
        self.backing = true;
        self.peak = 0.32; // Fixture level. Demo captures never open the microphone.
        self.inputs = vec![Input {
            name: "Studio microphone".into(),
            config: cpal::SupportedStreamConfig::new(
                2,
                cpal::SampleRate(48_000),
                cpal::SupportedBufferSize::Unknown,
                cpal::SampleFormat::F32,
            ),
            device: None,
        }];
        self.room = Room::available(&Project::default(), 0.).unwrap();
    }
    fn scan(&mut self, p: &Project) {
        self.notice = None;
        self.inputs.clear();
        let (tx, rx) = mpsc::channel();
        self.scan = Some(rx);
        let start = self.start;
        let snapshot = p.clone();
        std::thread::spawn(move || {
            let result =
                Room::available(&snapshot, start).and_then(|room| Ok((room, input::inputs()?)));
            let _ = tx.send(result);
        });
    }
    fn poll_scan(&mut self, ctx: &Context) {
        let Some(rx) = &self.scan else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(20));
                return;
            }
            Err(_) => Err(anyhow::anyhow!("Input scan stopped unexpectedly.")),
        };
        self.scan = None;
        match result {
            Ok((room, inputs)) => {
                self.room = room;
                self.selected = inputs
                    .iter()
                    .position(|d| Some(&d.name) == self.preferred.as_ref())
                    .unwrap_or(0);
                let selected = &inputs[self.selected];
                if Some(&selected.name) != self.preferred.as_ref()
                    || self.route.first + self.route.channels()
                        > selected.config.channels() as usize
                {
                    self.route = Route::default();
                }
                self.preferred = Some(selected.name.clone());
                self.inputs = inputs;
            }
            Err(e) => self.notice = Some(format!("{e:#}")),
        }
    }
    fn close(&mut self) {
        self.scan = None;
        self.inputs.clear();
        self.open = false;
        self.notice = None;
        self.live = None;
        self.reset_meter();
    }
    fn reset_meter(&mut self) {
        self.peak = 0.;
        self.clipped = false;
        self.confirm_discard = false;
    }
    fn draw(&mut self, ui: &mut Ui, position: &str, has_music: bool) -> Option<Command> {
        let mut cmd = None;
        let active = self.live.is_some();
        let checking = self.live.as_ref().is_some_and(Capture::checking);
        let finishing = self.live.as_ref().is_some_and(Capture::finishing);
        let live = active && !checking;
        let title = match &self.live {
            None => "Record audio",
            Some(_) if finishing => "Finishing take…",
            Some(c) if !c.ready() => "Opening input…",
            Some(_) if checking => "Checking levels",
            Some(c) if c.frames() == 0 => "Starting playback…",
            Some(_) => "Recording",
        };
        let time = if let Some(c) = &self.live
            && live
        {
            timer(c.frames() as f32 / c.rate as f32)
        } else {
            format!("Start   {position}")
        };

        ui.set_width(412.);
        ui.spacing_mut().item_spacing = vec2(8., 11.);
        let (head, _) = ui.allocate_exact_size(vec2(412., 25.), Sense::hover());
        let p = ui.painter();
        let left = head.left_center();
        p.circle_filled(left + vec2(6., 0.), 5.5, if checking { MINT } else { PINK });
        let g = p.layout_no_wrap(title.into(), bold(18.), FG);
        p.galley(ink_origin(&g, left + vec2(21., 0.), Align::Min), g, FG);
        text(
            p,
            head.right_center(),
            Align2::RIGHT_CENTER,
            time,
            14.,
            if live { PINK } else { DIM },
        );
        line(
            p,
            head.left_bottom() + vec2(0., 5.),
            head.right_bottom() + vec2(0., 5.),
            BORDER,
        );
        ui.add_space(2.);

        if self.scan.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking for inputs…");
            });
        }
        let mut enabled = false;
        if !self.inputs.is_empty() {
            ui.add_enabled_ui(!active, |ui| {
                ui.horizontal(|ui| {
                    if let Some(i) = selector(ui, 266., self.selected, self.inputs.len(), |i| {
                        self.inputs[i].name.clone()
                    }) {
                        self.selected = i;
                        self.preferred = Some(self.inputs[i].name.clone());
                        self.route = Route::default();
                        self.notice = None;
                    }
                    let width = self.inputs[self.selected].config.channels() as usize;
                    let route = |i| Route {
                        first: if i < width { i } else { 2 * (i - width) },
                        stereo: i >= width,
                    };
                    let current = if self.route.stereo {
                        width + self.route.first / 2
                    } else {
                        self.route.first
                    };
                    if let Some(i) =
                        selector(ui, 138., current, width + width / 2, |i| route(i).label())
                    {
                        self.route = route(i);
                        self.notice = None;
                    }
                });
            });
            let rate = self.inputs[self.selected].config.sample_rate().0;
            let limit = self
                .live
                .as_ref()
                .map_or_else(|| self.room.limit(rate, self.route), |c| c.limit);
            enabled = limit > 0;
            meter(ui, self.peak, self.clipped);
            let (spec, _) = ui.allocate_exact_size(vec2(412., 14.), Sense::hover());
            text(
                ui.painter(),
                spec.left_center(),
                Align2::LEFT_CENTER,
                format!("{} kHz   ·   24-bit", rate as f32 / 1000.),
                12.5,
                DIM,
            );
            let written = self.live.as_ref().map_or(0, Capture::frames);
            let remaining = timer(limit.saturating_sub(written) as f32 / rate as f32);
            text(
                ui.painter(),
                spec.right_center(),
                Align2::RIGHT_CENTER,
                format!("{remaining} available"),
                12.5,
                DIM,
            );
            if has_music {
                ui.add_enabled(
                    !active,
                    switch(&mut self.backing, "Play arrangement while recording", MINT),
                );
            }
            let help = if self.confirm_discard {
                "Discard this take? Recording continues until you choose."
            } else if live {
                "Space stops recording and keeps your take."
            } else if has_music && self.backing {
                "Use headphones. The arrangement plays once without looping."
            } else {
                "Your take will appear on a new audio track at the playhead."
            };
            label(ui, help);
            if !enabled {
                label(ui, "No recording time remains for this input.");
            }
        }
        if let Some(note) = &self.notice {
            ui.label(RichText::new(note).size(13.).color(AMBER));
        }
        ui.add_space(1.);
        ui.horizontal(|ui| {
            if !active && self.scan.is_none() && ui.ink_button("Rescan").clicked() {
                cmd = Some(Command::Scan);
            }
            if live && !finishing {
                if ui
                    .ink_button(if self.confirm_discard {
                        "Yes, discard"
                    } else {
                        "Discard"
                    })
                    .clicked()
                {
                    if self.confirm_discard {
                        cmd = Some(Command::Discard);
                    } else {
                        self.confirm_discard = true;
                    }
                }
                if self.confirm_discard && ui.ink_button("Back").clicked() {
                    self.confirm_discard = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if finishing {
                    ui.spinner();
                } else if live {
                    if button(ui, "Stop & keep", MINT).clicked() {
                        cmd = Some(Command::Stop);
                    }
                } else {
                    if enabled {
                        if button(ui, "Record", PINK).clicked() {
                            cmd = Some(Command::Record);
                        }
                        if ui
                            .ink_button(if checking {
                                "Stop check"
                            } else {
                                "Check levels"
                            })
                            .clicked()
                        {
                            cmd = Some(Command::Check);
                        }
                    }
                    if ui.ink_button("Cancel").clicked() {
                        cmd = Some(Command::Cancel);
                    }
                }
            });
        });
        cmd
    }
}

fn timer(seconds: f32) -> String {
    let tenths = (seconds * 10.) as u32;
    format!(
        "{:02}:{:02}.{}",
        tenths / 600,
        tenths / 10 % 60,
        tenths % 10
    )
}

fn selector(
    ui: &mut Ui,
    width: f32,
    current: usize,
    count: usize,
    label: impl Fn(usize) -> String,
) -> Option<usize> {
    let name = label(current);
    let hit = ui
        .allocate_ui_with_layout(
            vec2(width, 32.),
            Layout::top_down_justified(Align::Min),
            |ui| {
                ui.add(
                    InkButton::new(&name)
                        .min_size(vec2(width, 32.))
                        .dropdown()
                        .truncate(),
                )
            },
        )
        .inner
        .on_hover_text(name);
    let mut choice = None;
    Popup::menu(&hit).width(width).show(|ui| {
        ScrollArea::vertical()
            .max_height(200.)
            .show_rows(ui, 29., count, |ui, range| {
                ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                    for i in range {
                        let name = label(i);
                        if ui
                            .add(
                                InkButton::selectable(i == current, name.clone())
                                    .truncate()
                                    .min_size(vec2(0., 29.)),
                            )
                            .on_hover_text(name)
                            .clicked()
                        {
                            choice = Some(i);
                            ui.close();
                        }
                    }
                });
            });
    });
    choice
}

fn meter(ui: &mut Ui, peak: f32, clipped: bool) {
    let (bounds, _) = ui.allocate_exact_size(vec2(412., 18.), Sense::hover());
    let p = ui.painter();
    let db = 20. * peak.max(0.0001).log10();
    let value = if clipped {
        "Clip".into()
    } else if db <= -60. {
        "−∞ dB".into()
    } else {
        format!("{db:.1} dB")
    };
    text(
        p,
        bounds.right_center(),
        Align2::RIGHT_CENTER,
        value,
        13.,
        if clipped { PINK } else { FG },
    );
    let bars = Rect::from_min_size(bounds.min, vec2(340., 18.));
    p.rect_filled(bars, 4., BASE);
    for i in 0..48 {
        let threshold = -60. + i as f32 * 1.25;
        let color = if db <= threshold {
            RAISED
        } else if threshold >= -3. {
            PINK
        } else if threshold >= -12. {
            AMBER
        } else {
            MINT
        };
        p.rect_filled(
            Rect::from_min_size(bars.min + vec2(3. + i as f32 * 7., 3.), vec2(5., 12.)),
            1.,
            color,
        );
    }
}

impl Studio {
    pub(super) fn record_button(&mut self, ui: &mut Ui, key: Rect) {
        let hit = ui
            .interact(key, ui.id().with("record-input"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Record audio"));
        let armed = self.recording.live.is_some();
        let p = ui.painter();
        let face = key_face(p, key, &hit, if armed { PINK } else { RAISED }, armed);
        p.circle_filled(face.center(), 7., if armed { BASE } else { PINK });
        if hit
            .on_hover_text("Record from a microphone or line input")
            .clicked()
        {
            if self.file_job.is_some() || self.projects.open || self.pending.is_some() {
                self.status = "Finish opening or saving your project first.".into();
                return;
            }
            self.playing = false;
            self.auditioning = false;
            self.scrubbing = None;
            self.sync();
            let r = &mut self.recording;
            r.start = self.beat;
            r.backing = !self.project.tracks.is_empty() && r.start < self.project.beats();
            r.open = true;
            if cfg!(test) || self.capture.is_some() {
                r.example();
            } else {
                r.scan(&self.project);
            }
        }
    }
    fn start_input(&mut self, check: bool) -> Result<()> {
        anyhow::ensure!(
            self.recording.inputs[self.recording.selected]
                .device
                .is_some(),
            "Input unavailable."
        );
        let playback = if self.recording.backing {
            if self.player.as_ref().is_some_and(|p| p.status().3) {
                self.player = None;
            }
            self.open_player();
            if let Some(e) = self.error.take() {
                anyhow::bail!("{e} Or turn off arrangement playback.");
            }
            self.player.as_ref().map(audio::Player::next_playback)
        } else {
            None
        };
        let r = &mut self.recording;
        let input = &r.inputs[r.selected];
        let limit = r.room.limit(input.config.sample_rate().0, r.route);
        r.live = Some(Capture::start(
            input.clone(),
            r.route,
            limit,
            check,
            playback,
        )?);
        r.notice = None;
        r.close_after = false;
        r.reset_meter();
        Ok(())
    }
    fn finish_input(&mut self, keep: bool, close: bool) {
        let r = &mut self.recording;
        let Some(c) = &mut r.live else {
            r.close();
            return;
        };
        if c.finishing() {
            return;
        }
        c.finish(keep);
        r.close_after = close;
        if c.playing {
            c.playing = false;
            self.sync();
        }
    }
    fn poll_input(&mut self, ctx: &Context) {
        let r = &mut self.recording;
        let Some(c) = &mut r.live else { return };
        ctx.request_repaint_after(Duration::from_millis(16));
        let level = c.level();
        r.clipped |= level >= 1.;
        r.peak = level.max(r.peak * (-5. * ctx.input(|i| i.unstable_dt).clamp(0., 0.25)).exp());
        if !c.checking()
            && !c.finishing()
            && c.ready()
            && c.needs_playback
            && !c.playing
            && let Some(player) = &self.player
        {
            let mut song = self.project.clone();
            song.repeat = false;
            player.update(&song, r.start, true);
            c.playing = true;
        }
        if c.playing
            && r.notice.is_none()
            && let Some(player) = &self.player
        {
            if player.status().3 {
                r.notice = Some("Playback disconnected. The input is still active.".into());
            } else if player.missed_frames() > 0 {
                r.notice = Some("Playback skipped. Check the timing of this take.".into());
            }
        }
        let clock = self.project.clock();
        self.beat = (clock.beat(clock.seconds(r.start as f64) + c.frames() as f64 / c.rate as f64)
            as f32)
            .min(MAX_BEATS);
        let completed = match c.result.try_recv() {
            // Discard wins even when the input stopped at its limit and the
            // worker was already decoding a large take when the click arrived.
            Ok(_) if c.discarded() => Ok(None),
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Recording worker stopped unexpectedly.")),
        };
        self.beat = r.start;
        if c.playing
            && let Some(p) = &self.player
        {
            p.update(&self.project, self.beat, false);
        }
        r.live = None;
        match completed {
            Ok(Some(take)) => {
                r.close();
                self.insert_take(take);
            }
            Ok(None) if r.close_after => r.close(),
            Ok(None) => r.reset_meter(),
            Err(e) => {
                r.reset_meter();
                r.notice = Some(format!("{e:#}"));
            }
        }
    }
    fn insert_take(&mut self, take: Take) {
        let start = self.beat;
        let p = &mut self.project;
        let mut index = 1;
        let name = loop {
            let name = format!("Take {index:02}");
            if !p.tracks.iter().any(|t| t.name == name) {
                break name;
            }
            index += 1;
        };
        let duration = take.sample.seconds();
        let clock = p.clock();
        let beats = (clock.beat(clock.seconds(start as f64) + duration as f64) as f32 - start)
            .max(0.01)
            .min(MAX_BEATS - start);
        let mut clip = Clip::new(&name, start, beats);
        // A single-pass overdub can cross the current loop. Leave the markers
        // in place and let the first replay reach the end of the take.
        let crossed_loop = p.repeat && (start < p.loop_start || clip.end() > p.loop_end);
        if crossed_loop {
            p.repeat = false;
        }
        clip.sample = Some(p.samples.len());
        p.samples.push(take.sample);
        let mut track = Track::new(&name, Sound::Audio);
        track.clips.push(clip);
        p.tracks.push(track);
        let index = p.tracks.len() - 1;
        self.select(index, Some(0));
        self.dock = Dock::Editor;
        self.status = format!("Recorded {name}   ·   {}", timer(duration));
        if crossed_loop {
            self.status
                .push_str("   ·   Loop off to hear the full take");
        }
        if let Some(problem) = take.notice {
            self.error = Some(format!(
                "{problem} Kept {} of audio on {name}.",
                timer(duration)
            ));
        }
    }
    pub(super) fn recording_ui(&mut self, ctx: &Context) {
        if !self.recording.open {
            return;
        }
        self.recording.poll_scan(ctx);
        self.poll_input(ctx);
        if !self.recording.open {
            return;
        }
        let r = &mut self.recording;
        let position = self.project.meter.position(r.start);
        let has_music = !self.project.tracks.is_empty() && r.start < self.project.beats();
        let modal = Modal::new("record-input".into())
            .frame(Frame::window(&ctx.style()).inner_margin(18.))
            .show(ctx, |ui| r.draw(ui, &position, has_music));
        let closing = ctx.input(|i| i.viewport().close_requested());
        let active = r.live.as_ref().is_some_and(|c| !c.checking());
        let stop = active && ctx.input(|i| i.key_pressed(Key::Space) || i.key_pressed(Key::Home));
        if closing
            || stop
            || (modal.is_top_modal
                && !modal.any_popup_open
                && ctx.input(|i| i.key_pressed(Key::Escape)))
        {
            self.finish_input(active, true);
        } else if let Some(command) = modal.inner {
            match command {
                Command::Scan => {
                    if cfg!(test) || self.capture.is_some() {
                        r.example();
                    } else {
                        r.scan(&self.project);
                    }
                }
                Command::Cancel | Command::Discard => self.finish_input(false, true),
                Command::Stop => self.finish_input(true, true),
                Command::Check if r.live.is_some() => self.finish_input(false, false),
                Command::Record if r.live.is_some() => {
                    r.reset_meter();
                    r.live.as_ref().unwrap().record();
                }
                Command::Check | Command::Record => {
                    if let Err(e) = self.start_input(matches!(command, Command::Check)) {
                        self.recording.notice = Some(e.to_string());
                    }
                }
            }
            ctx.request_repaint();
        }
    }
}
