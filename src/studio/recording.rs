//! Recording is modal so an incoming take keeps its exact project, tempo and
//! insertion point. Microphone access starts only on Check levels or Record.
mod dictate;
mod input;
pub(crate) use dictate::RECORD_SECONDS;
pub(crate) use dictate::{dictate, record};
#[path = "recording/midi.rs"]
mod midi_input;
mod passes;
#[cfg(test)]
mod tests;

use super::*;
use input::{Capture, Input, Room, Route, Take};

type Scan = Receiver<Result<(Room, Vec<Input>)>>;
#[derive(Default)]
pub(super) struct Recorder {
    midi: midi_input::InputState,
    plan: passes::Plan,
    punch_limit: Option<usize>,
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
    another: bool,
    levels: std::collections::VecDeque<f32>,
    confirm_discard: bool,
    peak: f32,
    clipped: bool,
    notice: Option<String>,
}

enum Command {
    Cancel,
    Notes,
    Scan,
    Check,
    Record,
    Stop,
    Another,
    Discard,
}

impl Recorder {
    pub(super) fn example(&mut self) {
        self.open = true;
        self.backing = true;
        if std::env::var_os("VIBE_PUNCH").is_some() {
            (self.plan.punch, self.plan.from, self.plan.to) = (true, 5, 7);
        }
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
    /// Starts with this input when it is connected.
    pub(super) fn prefer(&mut self, input: Option<String>) {
        self.preferred = input;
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
    /// Whether a take is under way, from the first click of its count-in.
    pub(super) fn running(&self) -> bool {
        self.live.as_ref().is_some_and(|c| c.playing) || self.midi.running()
    }
    fn reset_meter(&mut self) {
        self.levels.clear();
        self.another = false;
        self.peak = 0.;
        self.clipped = false;
        self.confirm_discard = false;
    }
    fn draw(
        &mut self,
        ui: &mut Ui,
        position: &str,
        has_music: bool,
        project: &Project,
        beat: f32,
        opts: prompter::Options,
    ) -> Option<Command> {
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
            Some(c) if c.frames() == 0 && self.plan.count > 0 => "Count-in",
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

        let singing = live && project.cues.iter().any(|c| c.lyric);
        let width = if singing {
            (ui.ctx().screen_rect().width() - 80.).clamp(412., 820.)
        } else {
            412.
        };
        let time = match &self.live {
            Some(c) if live && c.playing && c.frames() == 0 && beat < self.start => {
                let beats =
                    ((self.start - beat) / project.meter.signature_at(self.start).unit()).ceil();
                format!("In {beats:.0}")
            }
            Some(c) if live && self.plan.looping => {
                let pass = c.frames() as f64
                    / c.rate as f64
                    / self.plan.period(project, self.start).max(0.001);
                format!("Pass {}   ·   {time}", pass.floor() as usize + 1)
            }
            _ => time,
        };
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(8., 11.);
        let (head, _) = ui.allocate_exact_size(vec2(width, 25.), Sense::hover());
        let p = ui.painter();
        let left = head.left_center();
        if checking {
            p.circle_filled(left + vec2(6., 0.), 5.5, MINT);
        } else {
            brand_dot(p, Id::new("input lamp"), left + vec2(6., 0.), 5.5);
        }
        let g = p.layout_no_wrap(title.into(), bold(18.), FG);
        p.galley(ink_origin(&g, left + vec2(21., 0.), Align::Min), g, FG);
        text(
            p,
            head.right_center(),
            Align2::RIGHT_CENTER,
            time,
            14.,
            if live { FG } else { DIM },
        );
        line(
            p,
            head.left_bottom() + vec2(0., 5.),
            head.right_bottom() + vec2(0., 5.),
            BORDER,
        );
        ui.add_space(2.);
        if !active && source_switch(ui, false) {
            cmd = Some(Command::Notes);
        }

        if self.scan.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking for inputs…");
            });
        }
        let mut enabled = false;
        if !self.inputs.is_empty() {
            if singing {
                let (rect, _) = ui.allocate_exact_size(
                    vec2(
                        width,
                        (ui.ctx().screen_rect().height() * 0.35).clamp(150., 310.),
                    ),
                    Sense::hover(),
                );
                let clock = project.clock();
                let shown =
                    clock.beat(clock.seconds(beat as f64) + opts.lead as f64 / 1000.) as f32;
                prompter::stage(ui, rect, project, shown, opts);
                ui.label(project.meter.place(beat.max(0.)));
            } else {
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
                if !active {
                    self.plan.setup(ui, project);
                }
            }
            let rate = self.inputs[self.selected].config.sample_rate().0;
            let limit = self
                .live
                .as_ref()
                .map_or_else(|| self.room.limit(rate, self.route), |c| c.limit);
            enabled = limit > 0;
            if active {
                let (area, _) = ui.allocate_exact_size(vec2(width, 44.), Sense::hover());
                let p = ui.painter();
                p.rect_filled(area, 6., BASE);
                let drift = brand_phase(ui.ctx(), Id::new("input meter"));
                for (i, &v) in self.levels.iter().rev().enumerate() {
                    let x = area.right() - 4. - i as f32 * (width - 8.) / 127.;
                    let dy = (v.min(1.).sqrt() * 18.).max(0.8);
                    let mid = pos2(x, area.center().y);
                    p.line_segment(
                        [mid - vec2(0., dy), mid + vec2(0., dy)],
                        Stroke::new(
                            2_f32,
                            if v >= 1. {
                                PINK
                            } else {
                                brand((1. - i as f32 / 127. - drift).abs())
                            },
                        ),
                    );
                }
            }
            meter(ui, self.peak, self.clipped, width);
            let (spec, _) = ui.allocate_exact_size(vec2(width, 14.), Sense::hover());
            text(
                ui.painter(),
                spec.left_center(),
                Align2::LEFT_CENTER,
                format!("{} kHz   ·   24-bit", rate as f32 / 1000.),
                12.5,
                DIM,
            );
            let written = self.live.as_ref().map_or(0, Capture::frames);
            let remaining = units::minutes(limit.saturating_sub(written) as f64 / rate as f64);
            let used = self.room.used_minutes();
            let cap = files::max_audio_minutes();
            let budget = if used >= 0.05 {
                format!("{used:.1} of {cap:.0} min used   ·   {remaining} available")
            } else {
                format!("0 of {cap:.0} min used   ·   {remaining} available")
            };
            text(
                ui.painter(),
                spec.right_center(),
                Align2::RIGHT_CENTER,
                budget,
                12.5,
                DIM,
            );
            if has_music && !live {
                ui.add_enabled(
                    !active,
                    switch(&mut self.backing, "Play arrangement while recording", MINT),
                );
            }
            let help = if self.confirm_discard {
                "Discard this take? Recording continues until you choose."
            } else if checking && self.clipped {
                "Clipping detected. Lower input gain and check again."
            } else if checking && self.peak < 0.01 {
                "Sing or play your loudest part. Check the input if the meter stays low."
            } else if checking {
                "Aim for peaks between −12 and −6 dB. Leave room for louder notes."
            } else if live {
                "Space keeps this take. Keep & retry returns to the same start."
            } else if has_music && self.backing {
                "Use headphones to keep playback out of the microphone."
            } else {
                "Check levels before recording."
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
                    if primary(ui, "Stop & keep").clicked() {
                        cmd = Some(Command::Stop);
                    }
                    if !self.confirm_discard && ui.ink_button("Keep & retry").clicked() {
                        cmd = Some(Command::Another);
                    }
                } else {
                    if enabled {
                        if ui
                            .add(
                                InkButton::new(RichText::new("Record").strong().color(BASE))
                                    .branded(),
                            )
                            .clicked()
                        {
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

mod controls;
use controls::*;
impl Studio {
    pub(super) fn record_button(&mut self, ui: &mut Ui, key: Rect) {
        let hit = ui
            .interact(key, ui.id().with("record-input"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        // A plugged-in keyboard and a selected instrument belong together.
        let notes = self.plugged.any() && self.plays_notes();
        let tip = match (notes, self.project.tracks.get(self.track)) {
            (true, Some(t)) => format!("Record {} from your keyboard", t.name),
            _ => "Record audio".into(),
        };
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &tip));
        hit.context_menu(|ui| {
            if ui.ink_button("Record audio").clicked() {
                self.open_recording();
                ui.close();
            }
            if ui.ink_button("Record MIDI").clicked() {
                self.open_midi();
                ui.close();
            }
        });
        let armed = self.recording.live.is_some();
        let p = ui.painter();
        if armed {
            let face = key_face(p, key, &hit, Color32::from_rgb(226, 44, 58), true);
            p.circle_filled(face.center(), 6., FG);
        } else {
            let face = toolbar::cap(p, key, &hit, false);
            p.circle_filled(face.center(), 6., FG);
        }
        if hit.on_hover_text(tip).clicked() {
            if notes {
                self.open_midi();
            } else {
                self.open_recording();
            }
        }
    }
    pub(crate) fn open_recording(&mut self) {
        if self.file_job.is_some() || self.projects.open || self.pending.is_some() {
            self.status = "Finish opening or saving your project first.".into();
            return;
        }
        self.section = None;
        self.playing = false;
        self.scrubbing = None;
        self.sync();
        let r = &mut self.recording;
        r.start = self.beat;
        self.play_origin = self.beat;
        let from = self.project.meter.bar_at(r.start);
        r.plan = passes::Plan {
            origin: r.start,
            from,
            to: from + 2,
            ..Default::default()
        };
        r.backing = !self.project.tracks.is_empty() && r.start < self.project.beats();
        r.open = true;
        if cfg!(test) || self.capture.is_some() {
            r.example();
        } else {
            r.scan(&self.project);
        }
    }
    fn start_input(&mut self, check: bool) -> Result<()> {
        anyhow::ensure!(
            self.recording.inputs[self.recording.selected]
                .device
                .is_some(),
            "Input unavailable."
        );
        let click = self.metronome.on || self.recording.plan.count > 0;
        let playback = if self.recording.backing || click {
            if self.player.as_ref().is_some_and(|p| p.status().2) {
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
        let rate = input.config.sample_rate().0;
        r.start = if r.plan.punch {
            self.project.meter.bar_start(r.plan.from.max(1))
        } else {
            r.plan.origin
        };
        let mut limit = Room::available(&self.project, r.start)?.limit(rate, r.route);
        r.punch_limit = None;
        if r.plan.punch {
            let passes = if r.plan.looping { 64. } else { 1. };
            let frames =
                (r.plan.period(&self.project, r.start) * rate as f64 * passes).round() as usize;
            if frames <= limit {
                r.punch_limit = Some(frames);
                limit = frames;
            }
        }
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
        if r.levels.len() == 128 {
            r.levels.pop_front();
        }
        r.levels.push_back(level);
        r.clipped |= level >= 1.;
        r.peak = level.max(r.peak * (-5. * ctx.input(|i| i.unstable_dt).clamp(0., 0.25)).exp());
        if !c.checking()
            && !c.finishing()
            && c.ready()
            && c.needs_playback
            && !c.playing
            && let Some(player) = &self.player
        {
            let (song, count) = r.plan.backing(&self.project, r.start, r.backing);
            let (_, delay) = count.lead(&song);
            c.delay(delay);
            c.playing = true;
            let m = self.metronome;
            player.click(if m.on { m.level } else { 0. }, m.level);
            player.record_along(song, count);
        }
        if c.playing
            && r.notice.is_none()
            && let Some(player) = &self.player
        {
            if player.status().2 {
                r.notice = Some("Playback disconnected. The input is still active.".into());
            } else if player.missed_frames() > 0 {
                r.notice = Some("Playback skipped. Check the timing of this take.".into());
            }
        }
        let clock = self.project.clock();
        self.beat = (clock.beat(clock.seconds(r.start as f64) + c.frames() as f64 / c.rate as f64)
            as f32)
            .min(MAX_BEATS);
        if c.playing
            && c.frames() == 0
            && r.plan.count > 0
            && let Some(player) = &self.player
        {
            self.beat = player.status().0;
        } else if r.plan.looping {
            let clock = self.project.clock();
            let elapsed = c.frames() as f64 / c.rate as f64;
            self.beat = clock.beat(
                clock.seconds(r.start as f64)
                    + elapsed.rem_euclid(r.plan.period(&self.project, r.start)),
            ) as f32;
        }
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
            Ok(Some(mut take)) => {
                if r.punch_limit.is_some() && take.notice == Some("Recording limit reached.") {
                    take.notice = None;
                }
                let another = r.another;
                r.close();
                self.insert_take(take);
                if another {
                    let r = &mut self.recording;
                    r.open = true;
                    r.scan(&self.project);
                    r.notice = Some(format!("{} · Ready for another pass", self.status));
                }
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
        let target = self
            .recording
            .plan
            .target
            .filter(|&i| p.tracks.get(i).is_some_and(|t| t.sound == Sound::Audio));
        let name = take_name(p, target);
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
        self.recording.plan.assign(p, &mut clip, duration);
        p.samples.push(take.sample);
        let mut moved = None;
        let index = target
            .filter(|&i| p.tracks[i].fits(start, clip.length, None))
            .unwrap_or_else(|| {
                let mut title = name.clone();
                if let Some(i) = target {
                    let old = &p.tracks[i].name;
                    title = next_name(p, old);
                    moved = Some(format!(
                        "No room on {old} there. Recorded on {title}   ·   {}",
                        timer(duration)
                    ));
                }
                p.tracks.push(Track::new(&title, Sound::Audio));
                p.tracks.len() - 1
            });
        let n = p.tracks[index].clips.len();
        p.tracks[index].clips.push(clip);
        self.select(index, Some(n));
        self.dock = Dock::Editor;
        self.status = moved.unwrap_or_else(|| format!("Recorded {name}   ·   {}", timer(duration)));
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
        if self.midi_ui(ctx) {
            return;
        }
        self.recording.poll_scan(ctx);
        self.poll_input(ctx);
        if !self.recording.open {
            return;
        }
        let r = &mut self.recording;
        let position = self.project.meter.place(if r.plan.punch {
            self.project.meter.bar_start(r.plan.from.max(1))
        } else {
            r.start
        });
        let has_music = !self.project.tracks.is_empty() && r.start < self.project.beats();
        let modal = Modal::new("record-input".into())
            .frame(Frame::window(&ctx.style()).fill(FLOATING).inner_margin(18.))
            .show(ctx, |ui| {
                r.draw(
                    ui,
                    &position,
                    has_music,
                    &self.project,
                    self.beat,
                    self.producer.studio_prefs().prompt,
                )
            });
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
                Command::Notes => {
                    self.finish_input(false, true);
                    self.open_midi();
                }
                Command::Another => {
                    r.another = true;
                    self.finish_input(true, false);
                }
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
/// The start of a name, short enough to add a number to.
fn short_name(name: &str) -> &str {
    let mut end = name.len().min(200);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}
/// Number takes after their track. A deleted take leaves its number unused.
fn take_name(p: &Project, target: Option<usize>) -> String {
    let Some(track) = target.map(|i| &p.tracks[i]) else {
        return (1..)
            .map(|n| format!("Take {n:02}"))
            .find(|name| !p.tracks.iter().any(|t| t.name == *name))
            .unwrap();
    };
    let start = format!("{} · take ", short_name(&track.name));
    // Takes that found no room are on other tracks and count too.
    let last = p
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| c.name.strip_prefix(&start)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{start}{}", last.saturating_add(1))
}
/// "Vocals" becomes "Vocals 2", or the first number that is free.
fn next_name(p: &Project, name: &str) -> String {
    (2..)
        .map(|n| format!("{} {n}", short_name(name)))
        .find(|name| !p.tracks.iter().any(|t| t.name == *name))
        .unwrap()
}
