//! Recording keeps an incoming take's exact project, tempo and insertion point,
//! so nothing else can be edited while one runs. The microphone opens only on
//! Check levels or Record.
mod dictate;
mod input;
pub(crate) use dictate::RECORD_SECONDS;
pub(crate) use dictate::{dictate, record};
pub(crate) use input::Route;
mod delay;
#[path = "recording/midi.rs"]
mod midi_input;
mod passes;
#[cfg(test)]
mod tests;

use super::*;
use input::{Capture, Input, Room, Take};

type Scan = Receiver<Result<(Room, Vec<Input>)>>;
/// The most inputs of one device to record together.
const LINES: usize = 8;

#[derive(Default)]
pub(super) struct Recorder {
    midi: midi_input::InputState,
    plan: passes::Plan,
    punch_limit: Option<usize>,
    pub(super) open: bool,
    /// Record was pressed and everything is set, so no options are shown.
    direct: bool,
    /// The song was already playing and goes on playing.
    joined: bool,
    /// Keep playing after this take.
    onward: bool,
    scan: Option<Scan>,
    inputs: Vec<Input>,
    selected: usize,
    preferred: Option<String>,
    /// Which of the device's inputs to record. The first goes to the chosen
    /// track, and each of the others to a new one.
    routes: Vec<Route>,
    room: Room,
    start: f32,
    backing: bool,
    hear: bool,
    ears: Option<audio::Ears>,
    live: Option<Capture>,
    close_after: bool,
    another: bool,
    levels: std::collections::VecDeque<f32>,
    confirm_discard: bool,
    peak: f32,
    clipped: bool,
    notice: Option<String>,
    probe: delay::Probe,
    /// Where the transport is, and Record in it, to stop a take from there.
    strip: [Option<Rect>; 2],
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
        self.fit_routes();
        self.room = Room::available(&Project::default(), 0.).unwrap();
    }
    /// The bar with a take under way, for pictures.
    pub(super) fn example_take(&mut self) {
        self.example();
        let (live, results) = Capture::simulated();
        std::mem::forget(results);
        self.live = Some(live);
    }
    /// Whether a take is carrying the playhead along.
    fn moving(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|c| !c.checking() && !c.finishing() && c.ready())
    }
    /// Starts with this input when it is connected.
    pub(super) fn prefer(&mut self, input: Option<String>) {
        self.preferred = input;
    }
    /// The transport, from the toolbar.
    pub(super) fn place(&mut self, strip: Rect) {
        self.strip[0] = Some(strip);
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
    /// True once, when the inputs have been found.
    fn poll_scan(&mut self, ctx: &Context) -> bool {
        let Some(rx) = &self.scan else { return false };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(20));
                return false;
            }
            Err(_) => Err(anyhow::anyhow!("Input scan stopped unexpectedly.")),
        };
        self.scan = None;
        match result {
            Ok((room, inputs)) => {
                self.room = room;
                let known = inputs
                    .iter()
                    .position(|d| Some(&d.name) == self.preferred.as_ref());
                if known.is_none() {
                    self.routes = vec![Route::default()];
                    if let Some(name) = self.preferred.as_ref().filter(|_| self.direct) {
                        // Never record a different microphone without asking.
                        self.notice = Some(format!("{name} isn’t connected. Choose an input."));
                        self.direct = false;
                    }
                }
                self.selected = known.unwrap_or(0);
                self.preferred = Some(inputs[self.selected].name.clone());
                self.inputs = inputs;
                self.fit_routes();
                true
            }
            Err(e) => {
                self.notice = Some(format!("{e:#}"));
                self.direct = false;
                false
            }
        }
    }
    /// Drops inputs the device does not have.
    fn fit_routes(&mut self) {
        let width = self.inputs[self.selected].config.channels() as usize;
        self.routes.retain(|r| r.first + r.channels() <= width);
        self.routes.truncate(LINES);
        if self.routes.is_empty() {
            self.routes.push(Route::default());
        }
    }
    fn close(&mut self) {
        self.scan = None;
        self.inputs.clear();
        self.open = false;
        self.direct = false;
        self.joined = false;
        self.notice = None;
        self.live = None;
        self.ears = None;
        self.reset_meter();
    }
    /// Whether a take is under way, from the first click of its count-in.
    pub(super) fn running(&self) -> bool {
        self.live.as_ref().is_some_and(|c| !c.checking()) || self.midi.running()
    }
    fn reset_meter(&mut self) {
        self.levels.clear();
        self.another = false;
        self.peak = 0.;
        self.clipped = false;
        self.confirm_discard = false;
    }
    /// How far behind what is heard comes, in milliseconds.
    fn behind(&self) -> Option<f32> {
        let lag = self.live.as_ref()?.lag() as f32;
        Some((self.ears.as_ref()?.behind() + lag) * 1000.)
    }

    /// The options, before a take.
    fn page(
        &mut self,
        ui: &mut Ui,
        has_music: bool,
        project: &Project,
        first: bool,
    ) -> Option<Command> {
        let mut cmd = None;
        let active = self.live.is_some();
        let checking = self.live.as_ref().is_some_and(Capture::checking);
        ui.add_enabled_ui(!active, |ui| {
            if source_switch(ui, false) {
                cmd = Some(Command::Notes);
            }
        });
        if self.scan.is_some() {
            ui.horizontal(|ui| {
                ui.set_min_height(32.);
                ui.spinner();
                ui.label("Looking for inputs…");
            });
        } else {
            ui.add_enabled_ui(!active, |ui| self.device_row(ui, &mut cmd));
        }
        let mut enabled = false;
        if !self.inputs.is_empty() {
            ui.add_enabled_ui(!active, |ui| {
                self.lines(ui, project);
                count_in(ui, &mut self.plan.count);
                self.plan.punch(ui, project);
            });
            let rate = self.inputs[self.selected].config.sample_rate().0;
            let limit = match &self.live {
                Some(c) => c.limit,
                None => self.room.limit(rate, &self.routes),
            };
            enabled = limit > 0;
            meter(ui, self.peak, self.clipped, WIDTH);
            self.budget(ui, rate, limit);
            ui.spacing_mut().item_spacing.y = 7.;
            if has_music {
                ui.add_enabled(
                    !active,
                    switch(&mut self.backing, "Play the song while recording", MINT),
                );
            }
            ui.horizontal(|ui| {
                ui.add_enabled(!active, switch(&mut self.hear, "Hear the input", MINT))
                    .on_hover_text("Needs headphones, or the speakers feed the microphone.");
                if let Some(ms) = self.behind().filter(|_| checking) {
                    label(ui, &format!("About {ms:.0} ms behind"));
                }
            });
            let help = if !enabled {
                "No recording time remains for this input."
            } else if checking && self.clipped {
                "Clipping detected. Lower input gain and check again."
            } else if checking && self.peak < 0.01 {
                "Sing or play your loudest part. Check the input if the meter stays low."
            } else if checking {
                "Aim for peaks between −12 and −6 dB. Leave room for louder notes."
            } else if self.hear || has_music && self.backing {
                "Use headphones to keep playback out of the microphone."
            } else {
                "Check levels before recording."
            };
            label(ui, help);
        }
        self.warning(ui);
        if first && self.notice.is_none() {
            label(
                ui,
                "Next time Record starts right away. Right-click it for these options.",
            );
        }
        settle(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if enabled {
                let record = InkButton::new(RichText::new("Record").strong().color(BASE));
                if ui.add(record.branded()).clicked() {
                    cmd = Some(Command::Record);
                }
                let check = if checking {
                    "Stop check"
                } else {
                    "Check levels"
                };
                if ui.ink_button(check).clicked() {
                    cmd = Some(Command::Check);
                }
            }
            if ui.ink_button("Cancel").clicked() {
                cmd = Some(Command::Cancel);
            }
        });
        cmd
    }
    fn warning(&self, ui: &mut Ui) {
        if let Some(note) = &self.notice {
            ui.label(RichText::new(note).size(13.).color(AMBER));
        }
    }
    fn device_row(&mut self, ui: &mut Ui, cmd: &mut Option<Command>) {
        ui.horizontal(|ui| {
            let count = self.inputs.len();
            if count > 0
                && let Some(i) = selector(ui, WIDTH - 84., self.selected, count, |i| {
                    self.inputs[i].name.clone()
                })
            {
                self.selected = i;
                self.preferred = Some(self.inputs[i].name.clone());
                self.routes = vec![Route::default()];
                self.notice = None;
            }
            if ui
                .add(InkButton::new("Rescan").min_size(vec2(76., 32.)))
                .on_hover_text("Look for inputs again")
                .clicked()
            {
                *cmd = Some(Command::Scan);
            }
        });
    }
    /// Which inputs go where.
    fn lines(&mut self, ui: &mut Ui, project: &Project) {
        let width = self.inputs[self.selected].config.channels() as usize;
        let route = |i| Route {
            first: if i < width { i } else { 2 * (i - width) },
            stereo: i >= width,
        };
        let mut gone = None;
        for i in 0..self.routes.len() {
            ui.horizontal(|ui| {
                ui.set_min_height(32.);
                let r = self.routes[i];
                let now = if r.stereo {
                    width + r.first / 2
                } else {
                    r.first
                };
                if let Some(new) = selector(ui, 158., now, width + width / 2, |i| route(i).label())
                {
                    self.routes[i] = route(new);
                    self.notice = None;
                }
                ui.label("into");
                if i == 0 {
                    self.plan.target(ui, project);
                    self.add_line(ui, project, width);
                } else {
                    ui.label("New audio track");
                    if ui.add(InkButton::new("Remove").small()).clicked() {
                        gone = Some(i);
                    }
                }
            });
        }
        if let Some(i) = gone {
            self.routes.remove(i);
        }
    }
    /// Adds an input that no line uses yet. Each becomes its own track.
    fn add_line(&mut self, ui: &mut Ui, project: &Project, width: usize) {
        // An input that no line uses yet.
        let used = |c: usize| {
            let covers = |r: &Route| (r.first..r.first + r.channels()).contains(&c);
            self.routes.iter().any(covers)
        };
        let room = project.tracks.len() + self.routes.len() < MAX_TRACKS;
        if let Some(first) = (0..width).find(|c| !used(*c))
            && self.routes.len() < LINES
            && room
            && ui
                .add(InkButton::new("").leading(Icon::Plus, FG))
                .on_hover_text("Record another input at the same time, on its own track")
                .clicked()
        {
            self.routes.push(Route {
                first,
                stereo: false,
            });
        }
    }
    fn budget(&self, ui: &mut Ui, rate: u32, limit: usize) {
        let (spec, _) = ui.allocate_exact_size(vec2(WIDTH, 14.), Sense::hover());
        let font = FontId::proportional(12.5);
        let format = format!("{} kHz   ·   24-bit", rate as f32 / 1000.);
        let p = ui.painter();
        p.text(
            spec.left_center(),
            Align2::LEFT_CENTER,
            format,
            font.clone(),
            DIM,
        );
        let written = self.live.as_ref().map_or(0, Capture::frames);
        let remaining = units::minutes(limit.saturating_sub(written) as f64 / rate as f64);
        let used = self.room.used_minutes();
        let used = if used >= 0.05 {
            format!("{used:.1}")
        } else {
            "0".into()
        };
        let cap = files::max_audio_minutes();
        let text = format!("{used} of {cap:.0} min used   ·   {remaining} available");
        p.text(spec.right_center(), Align2::RIGHT_CENTER, text, font, DIM);
    }

    /// The bar, while a take runs.
    fn bar(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        beat: f32,
        opts: prompter::Options,
    ) -> Option<Command> {
        let mut cmd = None;
        let width = ui.available_width();
        let finishing = self.live.as_ref().is_some_and(Capture::finishing);
        let title = match &self.live {
            None => "Opening input…",
            Some(_) if finishing => "Finishing take…",
            Some(c) if !c.ready() => "Opening input…",
            Some(c) if c.frames() == 0 && self.plan.count > 0 => "Count-in",
            Some(c) if c.frames() == 0 => "Starting playback…",
            Some(_) => "Recording",
        };
        let time = match &self.live {
            Some(c) if c.playing && c.frames() == 0 && beat < self.start => {
                let unit = project.meter.signature_at(self.start).unit();
                format!("{:.0}", ((self.start - beat) / unit).ceil())
            }
            Some(c) if c.frames() > 0 => {
                let seconds = c.frames() as f64 / c.rate as f64;
                let time = timer(seconds as f32);
                if self.plan.looping {
                    let pass = seconds / self.plan.period(project, self.start).max(0.001);
                    format!("Pass {}  {time}", pass.floor() as usize + 1)
                } else {
                    time
                }
            }
            _ => String::new(),
        };
        if project.cues.iter().any(|c| c.lyric) && self.live.is_some() {
            let tall = (ui.ctx().screen_rect().height() * 0.3).clamp(130., 270.);
            let (rect, _) = ui.allocate_exact_size(vec2(width, tall), Sense::hover());
            let clock = project.clock();
            let ahead = opts.lead as f64 / 1000.;
            let shown = clock.beat(clock.seconds(beat as f64) + ahead) as f32;
            prompter::stage(ui, rect, project, shown, opts);
        }
        self.warning(ui);
        ui.horizontal(|ui| {
            lamp(ui, title, &time);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.confirm_discard {
                    if ui.ink_button("Keep recording").clicked() {
                        self.confirm_discard = false;
                    }
                    if ui.ink_button("Yes, discard").clicked() {
                        cmd = Some(Command::Discard);
                    }
                } else if finishing {
                    ui.spinner();
                } else if self.live.is_none() {
                    if ui.ink_button("Cancel").clicked() {
                        cmd = Some(Command::Cancel);
                    }
                } else {
                    if primary(ui, "Stop & keep").clicked() {
                        cmd = Some(Command::Stop);
                    }
                    if !self.joined
                        && ui
                            .ink_button("Keep & retry")
                            .on_hover_text("Records another take from the same place")
                            .clicked()
                    {
                        cmd = Some(Command::Another);
                    }
                    if ui.ink_button("Discard").clicked() {
                        self.confirm_discard = true;
                    }
                }
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width().max(0.), 30.), Sense::hover());
                self.wave(ui, r);
            });
        });
        cmd
    }
    /// The last two seconds of input. Red is too loud.
    fn wave(&self, ui: &Ui, r: Rect) {
        if r.width() < 24. {
            return;
        }
        let p = ui.painter();
        p.rect_filled(r, 5., BASE);
        let drift = brand_phase(ui.ctx(), Id::new("input meter"));
        let step = 3.;
        let room = ((r.width() - 8.) / step) as usize;
        for (i, &v) in self.levels.iter().rev().take(room).enumerate() {
            let x = r.right() - 4. - i as f32 * step;
            let dy = (v.min(1.).sqrt() * 12.).max(0.8);
            let ink = if v >= 1. {
                PINK
            } else {
                brand((1. - i as f32 / 127. - drift).abs())
            };
            p.vline(
                x,
                r.center().y - dy..=r.center().y + dy,
                Stroke::new(2_f32, ink),
            );
        }
    }
}

mod controls;
use controls::*;
impl Studio {
    pub(super) fn record_button(&mut self, ui: &mut Ui, key: Rect) {
        self.recording.strip[1] = Some(key);
        let hit = ui
            .interact(key, ui.id().with("record-input"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let notes = self.records_notes();
        let what = match self.project.tracks.get(self.track) {
            Some(t) if notes => format!("Record notes into {}", t.name),
            Some(t) if passes::takes_sound(t) => format!("Record audio into {}", t.name),
            _ => "Record audio".into(),
        };
        let tip = super::shortcuts::Command::Record.tip(&what, &self.producer);
        let tip = format!("{tip}\nRight-click for options");
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &what));
        crate::skin::context_menu(&hit, |ui| {
            if ui.ink_button("Audio options…").clicked() {
                self.open_recording();
                ui.close();
            }
            if ui.ink_button("MIDI options…").clicked() {
                self.open_midi();
                ui.close();
            }
            ui.separator();
            let mut prefs = self.producer.studio_prefs();
            if ui
                .add(switch(&mut prefs.record.direct, "Start right away", MINT))
                .on_hover_text("Off shows the options before every take.")
                .changed()
            {
                self.producer.set_studio_prefs(prefs);
            }
        });
        let armed = self.recording.open && (self.recording.direct || self.recording.running());
        let p = ui.painter();
        if armed {
            let face = key_face(p, key, &hit, Color32::from_rgb(226, 44, 58), true);
            p.circle_filled(face.center(), 6., FG);
        } else {
            let face = toolbar::cap(p, key, &hit, false);
            p.circle_filled(face.center(), 6., FG);
        }
        if hit.on_hover_text(tip).clicked() {
            self.record_now();
        }
    }
    /// What Record would take down: notes, or sound.
    fn records_notes(&self) -> bool {
        let prefs = self.producer.studio_prefs().record;
        let track = self.project.tracks.get(self.track);
        if track.is_some_and(passes::takes_sound) {
            false
        } else if self.plugged.any() && self.plays_notes() {
            // A plugged-in keyboard and a selected instrument belong together.
            true
        } else {
            prefs.notes && prefs.keys
        }
    }
    /// Record, from its button or key. It starts at once with the choices of
    /// the last take, and joins a song that is playing.
    pub(crate) fn record_now(&mut self) {
        if self.recording.open {
            return;
        }
        let notes = self.records_notes();
        let prefs = self.producer.studio_prefs().record;
        let known = if notes { prefs.notes } else { prefs.sound };
        self.begin_recording(notes, prefs.direct && known);
    }
    pub(crate) fn open_recording(&mut self) {
        self.begin_recording(false, false);
    }
    /// Recording needs the project to itself.
    fn can_record(&mut self) -> bool {
        let busy = self.file_job.is_some() || self.projects.open || self.pending.is_some();
        if busy {
            self.status = "Finish opening or saving your project first.".into();
        }
        !busy
    }
    fn begin_recording(&mut self, notes: bool, direct: bool) {
        if !self.can_record() {
            return;
        }
        self.section = None;
        self.scrubbing = None;
        let joined = direct && self.playing;
        if notes {
            self.set_up_midi(direct, joined);
            return;
        }
        if !joined {
            self.playing = false;
            self.sync();
            self.play_origin = self.beat;
        }
        let prefs = self.producer.studio_prefs().record;
        let target = Some(self.track)
            .filter(|&i| self.project.tracks.get(i).is_some_and(passes::takes_sound));
        let r = &mut self.recording;
        r.start = self.beat;
        r.direct = direct;
        r.joined = joined;
        r.onward = false;
        let from = self.project.meter.bar_at(r.start);
        r.plan = passes::Plan {
            count: prefs.count,
            target,
            origin: r.start,
            from,
            to: from + 2,
            ..Default::default()
        };
        r.backing =
            prefs.backing && !self.project.tracks.is_empty() && r.start < self.project.beats();
        r.hear = prefs.hear;
        r.routes = prefs.routes;
        r.open = true;
        if cfg!(test) || self.capture.is_some() {
            let backing = r.backing;
            r.example();
            r.backing = backing;
            if direct {
                self.start_take(false);
            }
        } else {
            r.scan(&self.project);
        }
    }
    /// Keeps these choices for the next press of Record.
    fn remember_recording(&mut self) {
        let mut prefs = self.producer.studio_prefs();
        let r = &self.recording;
        let to = &mut prefs.record;
        (to.sound, to.keys) = (true, false);
        to.count = r.plan.count;
        if !self.project.tracks.is_empty() && r.start < self.project.beats() {
            to.backing = r.backing;
        }
        to.hear = r.hear;
        to.routes = r.routes.clone();
        self.producer.set_studio_prefs(prefs);
        let mut devices = self.producer.devices().clone();
        if let Some(input) = r.inputs.get(r.selected)
            && input.device.is_some()
            && devices.input.as_ref() != Some(&input.name)
        {
            devices.input = Some(input.name.clone());
            devices.delay = None;
            self.producer.set_devices(devices);
        }
    }
    fn start_take(&mut self, check: bool) {
        if let Err(e) = self.start_input(check) {
            let r = &mut self.recording;
            r.notice = Some(e.to_string());
            (r.direct, r.joined, r.ears) = (false, false, None);
            // The options come up, so the song waits for them.
            if self.playing {
                self.playing = false;
                self.sync();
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
        let joined = self.recording.joined && self.playing;
        let click = self.metronome.on || self.recording.plan.count > 0;
        let playback = if !joined && (self.recording.backing || click) {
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
        let hidden = self.producer.devices().delay.unwrap_or_default().hidden;
        let r = &mut self.recording;
        r.joined = joined;
        let input = &r.inputs[r.selected];
        let rate = input.config.sample_rate().0;
        r.start = if joined {
            self.beat
        } else if r.plan.punch {
            self.project.meter.bar_start(r.plan.from.max(1))
        } else {
            r.plan.origin
        };
        Room::holds(&self.project, r.routes.len())?;
        let mut limit = Room::available(&self.project, r.start)?.limit(rate, &r.routes);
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
        r.notice = None;
        r.ears = None;
        let mut heard = None;
        if r.hear {
            match audio::Ears::open(rate) {
                Ok((to, ears)) => (heard, r.ears) = (Some(to), Some(ears)),
                // The take matters more than hearing it.
                Err(e) => r.notice = Some(format!("You won’t hear the input. {e}")),
            }
        }
        r.live = Some(Capture::start(
            input.clone(),
            r.routes.clone(),
            limit,
            check,
            playback,
            f64::from(hidden) / 1000.,
            heard,
        )?);
        r.close_after = false;
        r.reset_meter();
        if joined {
            self.play_through();
        }
        Ok(())
    }
    /// Whether the playhead moves by itself: the song plays or a take runs.
    pub(crate) fn rolling(&self) -> bool {
        self.playing || self.recording.moving()
    }
    /// Lets the song that plays run on past its loop and its end during a take.
    fn play_through(&self) {
        if let Some(player) = &self.player {
            let mut song = self.project.clone();
            song.repeat = false;
            player.refresh_song(song, self.beat, false, Some(MAX_BEATS));
        }
    }
    /// After a take that joined the song: play on as before, or stop.
    fn part_from_song(&mut self, onward: bool) {
        if !self.playing {
            return;
        }
        if onward {
            if let Some(player) = &self.player {
                player.refresh(&self.project, self.beat, false);
            }
        } else {
            self.playing = false;
            self.meters.stop();
            self.sync();
        }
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
        if self.recording.joined {
            self.part_from_song(self.recording.onward);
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
        if (c.playing || r.joined)
            && r.notice.is_none()
            && let Some(player) = &self.player
        {
            if player.status().2 {
                r.notice = Some("Playback disconnected. The input is still active.".into());
            } else if c.playing && player.missed_frames() > 0 {
                r.notice = Some("Playback skipped. Check the timing of this take.".into());
            }
        }
        if r.ears.as_ref().is_some_and(audio::Ears::failed) {
            r.ears = None;
            r.notice = Some("The headphones went away. The take goes on.".into());
        }
        let clock = self.project.clock();
        if r.joined {
            // The song keeps the time. The take began where it was heard then.
            if let Some(began) = c.began().filter(|_| !r.plan.placed)
                && let Some((beat, since)) = self
                    .player
                    .as_ref()
                    .and_then(audio::Player::audible_position)
            {
                let heard = clock.seconds(f64::from(beat)) + since;
                r.start = clock.beat((heard - began.elapsed().as_secs_f64()).max(0.)) as f32;
                r.plan.placed = true;
            }
        } else {
            let elapsed = c.frames() as f64 / c.rate as f64;
            self.beat = (clock.beat(clock.seconds(r.start as f64) + elapsed) as f32).min(MAX_BEATS);
            if c.playing
                && c.frames() == 0
                && r.plan.count > 0
                && let Some(player) = &self.player
            {
                self.beat = player.status().0;
            } else if r.plan.looping {
                let period = r.plan.period(&self.project, r.start);
                self.beat =
                    clock.beat(clock.seconds(r.start as f64) + elapsed.rem_euclid(period)) as f32;
            }
        }
        let completed = match c.result.try_recv() {
            // Discard wins even when the input stopped at its limit and the
            // worker was already decoding a large take when the click arrived.
            Ok(_) if c.discarded() => Ok(None),
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Recording worker stopped unexpectedly.")),
        };
        if r.joined {
            // It can end by itself, at its limit or without its input.
            if !c.finishing() {
                self.part_from_song(true);
            }
        } else {
            self.beat = r.start;
            if c.playing
                && let Some(p) = &self.player
            {
                p.update(&self.project, self.beat, false);
            }
        }
        let r = &mut self.recording;
        r.live = None;
        r.ears = None;
        match completed {
            Ok(Some(mut take)) => {
                if r.punch_limit.is_some() && take.notice == Some("Recording limit reached.") {
                    take.notice = None;
                }
                let (another, start) = (r.another, r.start);
                let choices = (r.plan.target, r.routes.clone());
                r.close();
                self.insert_take(take, start);
                if another {
                    let r = &mut self.recording;
                    r.open = true;
                    // The retry goes beside this take, not on top of it.
                    (r.plan.target, r.routes) = choices;
                    r.direct = true;
                    r.scan(&self.project);
                }
            }
            Ok(None) if r.close_after => r.close(),
            Ok(None) => r.reset_meter(),
            Err(e) => {
                r.reset_meter();
                (r.direct, r.joined) = (false, false);
                r.notice = Some(format!("{e:#}"));
            }
        }
    }
    fn insert_take(&mut self, take: Take, start: f32) {
        let mut target = self.recording.plan.target;
        let several = take.samples.len();
        let mut heading = String::new();
        for (n, sample) in take.samples.into_iter().enumerate() {
            let name = self.insert_sample(sample, target.take(), start);
            if n == 0 {
                heading = name;
            }
        }
        if several > 1 {
            self.status = format!("Recorded {several} inputs, each on its own track");
        }
        if let Some(problem) = take.notice {
            self.error = Some(format!("{problem} Kept what was recorded on {heading}."));
        }
    }
    /// Puts one input's recording on a track, and says what it is called.
    fn insert_sample(
        &mut self,
        sample: Arc<files::Sample>,
        target: Option<usize>,
        start: f32,
    ) -> String {
        let p = &mut self.project;
        let target = target.filter(|&i| p.tracks.get(i).is_some_and(|t| t.sound == Sound::Audio));
        let name = take_name(p, target);
        let duration = sample.seconds();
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
        p.samples.push(sample);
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
        name
    }
    pub(super) fn recording_ui(&mut self, ctx: &Context) {
        if !self.recording.open {
            return;
        }
        if self.midi_ui(ctx) {
            return;
        }
        if self.recording.poll_scan(ctx) && self.recording.direct {
            self.start_take(false);
        }
        if self.recording.joined && !self.recording.direct {
            // The options came up instead, and they wait at this place.
            self.recording.joined = false;
            (self.recording.start, self.recording.plan.origin) = (self.beat, self.beat);
            self.part_from_song(false);
        }
        self.poll_input(ctx);
        if !self.recording.open {
            return;
        }
        let r = &mut self.recording;
        let place = if r.plan.punch {
            self.project.meter.bar_start(r.plan.from.max(1))
        } else {
            r.start
        };
        let place = format!("Start   {}", self.project.meter.place(place));
        let has_music = !self.project.tracks.is_empty() && r.start < self.project.beats();
        let active = r.live.as_ref().is_some_and(|c| !c.checking());
        let record = self.producer.studio_prefs();
        let first = !record.record.sound && record.record.direct;
        let (command, top, popup, away) = if active || r.direct {
            let shown = running(ctx, |ui| r.bar(ui, &self.project, self.beat, record.prompt));
            (shown.inner, shown.is_top_modal, shown.any_popup_open, false)
        } else {
            let (shown, away) = options(ctx, "Record audio", &place, |ui| {
                r.page(ui, has_music, &self.project, first)
            });
            (shown.inner, shown.is_top_modal, shown.any_popup_open, away)
        };
        let closing = ctx.input(|i| i.viewport().close_requested());
        let stop = active.then(|| self.stop_pressed(ctx)).flatten();
        let escape = top && !popup && ctx.input(|i| i.key_pressed(Key::Escape));
        if closing || stop.is_some() || escape || away {
            self.recording.onward = stop == Some(true);
            self.finish_input(active, true);
        } else if let Some(command) = command {
            let r = &mut self.recording;
            match command {
                Command::Scan => {
                    if cfg!(test) || self.capture.is_some() {
                        r.example();
                    } else {
                        r.scan(&self.project);
                    }
                }
                Command::Cancel | Command::Discard => {
                    // Without the take, a song it joined plays on.
                    r.onward = true;
                    self.finish_input(false, true);
                }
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
                    self.remember_recording();
                }
                Command::Check => self.start_take(true),
                Command::Record => {
                    self.remember_recording();
                    self.start_take(false);
                }
            }
            ctx.request_repaint();
        }
    }
    /// Whether something that ends a take was pressed: Record, which lets a song
    /// that was playing play on (`true`), or the rest of the transport.
    fn stop_pressed(&self, ctx: &Context) -> Option<bool> {
        let [strip, record] = self.recording.strip;
        let at = ctx.input(|i| {
            i.pointer
                .primary_pressed()
                .then(|| i.pointer.interact_pos())
        });
        let on = |r: Option<Rect>| {
            at.flatten()
                .is_some_and(|at| r.is_some_and(|r| r.contains(at)))
        };
        if on(record) || self.pressed(ctx, super::shortcuts::Command::Record) {
            Some(true)
        } else {
            let keys = ctx.input(|i| i.key_pressed(Key::Space) || i.key_pressed(Key::Home));
            (keys || on(strip)).then_some(false)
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
