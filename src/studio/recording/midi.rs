//! Played and typed notes share one timestamped path into the song.
use super::*;
use crate::{editor::Snap, model::Control};
use std::{collections::BTreeMap, time::Instant};

#[derive(Default)]
struct Performance {
    /// The sounding note of each channel and key, with the beat it was really played.
    held: BTreeMap<(u8, u8), (usize, f32)>,
    /// The latest note of each channel and key.
    last: BTreeMap<(u8, u8), usize>,
    notes: Vec<Note>,
    controls: Vec<ControlPoint>,
}
impl Performance {
    fn release(&mut self, key: (u8, u8), beat: f32) {
        if let Some((i, onset)) = self.held.remove(&key) {
            self.notes[i].duration = (beat - onset).max(MIN_NOTE_BEATS);
        }
    }
    /// Snapping moves the start and keeps the length that was played.
    fn press(&mut self, key: (u8, u8), beat: f32, velocity: f32, grid: Option<f32>) {
        let start = grid.map_or(beat, |g| (beat / g).round() * g);
        if let Some(&i) = self.last.get(&key) {
            let n = &mut self.notes[i];
            if grid.is_some() && n.start == start {
                // Two strikes on one grid line are one note, as loud as the louder.
                n.velocity = n.velocity.max(velocity);
                self.held.insert(key, (i, beat));
                return;
            }
            if n.start + n.duration > start {
                n.duration = (start - n.start).max(MIN_NOTE_BEATS);
            }
        }
        if self.notes.len() < 100_000 {
            self.held.insert(key, (self.notes.len(), beat));
            self.last.insert(key, self.notes.len());
            self.notes
                .push(Note::new(key.1, start, MIN_NOTE_BEATS, velocity));
        }
    }
    fn finish(&mut self, b: f32) {
        while let Some(&key) = self.held.keys().next() {
            self.release(key, b);
        }
    }
    fn feed(&mut self, bytes: &[u8], beat: f32, grid: Option<f32>) {
        let &[status, a, ref rest @ ..] = bytes else {
            return;
        };
        let kind = status >> 4;
        if !(8..=14).contains(&kind) || kind == 12 || (kind != 13 && rest.is_empty()) || a > 127 {
            return;
        }
        let b = rest.first().copied().unwrap_or(0).min(127);
        let key = (status & 15, a);
        let unit = |x: u8| x as f32 / 127.;
        let (control, value) = match kind {
            8 | 9 => {
                self.release(key, beat);
                if kind == 9 && b != 0 {
                    self.press(key, beat, unit(b), grid);
                }
                return;
            }
            10 => {
                if let Some(&(i, _)) = self.held.get(&key) {
                    self.notes[i].expression.pressure = unit(b);
                }
                return;
            }
            11 => (
                match a {
                    1 => Control::Modulation,
                    11 => Control::Expression,
                    64 => Control::Sustain,
                    _ => Control::Cc(a),
                },
                unit(b),
            ),
            13 => (Control::Pressure, unit(a)),
            14 => (
                Control::PitchBend,
                ((b as i32 * 128 + a as i32) - 8192) as f32 / 4096.,
            ),
            _ => return,
        };
        if self.controls.len() < MAX_CONTROL_POINTS {
            self.controls.push(ControlPoint {
                control,
                beat,
                value,
                glide: false,
            });
        }
    }
    fn commit(mut self, track: &mut Track, start: f32, end: f32, replace: bool) -> Option<usize> {
        self.finish(end - start);
        self.notes.retain(|n| start + n.start < MAX_BEATS);
        if self.notes.is_empty() && self.controls.is_empty() {
            return None;
        }
        let mut length = (end - start).max(0.01);
        for n in &self.notes {
            length = length.max(n.start + n.duration);
        }
        if replace {
            for c in &mut track.clips {
                if c.start >= end || c.end() <= start {
                    continue;
                }
                let range = (start - c.start)..(end - c.start);
                c.notes.retain(|n| !range.contains(&n.start));
                c.controls.retain(|q| !range.contains(&q.beat));
            }
        }
        // Insert events into existing clips and create regions only for gaps.
        // This keeps older clips accessible in the single-lane arrangement.
        let limit = (start + length).min(MAX_BEATS);
        let mut cursor = start;
        let mut spans: Vec<_> = track
            .clips
            .iter()
            .filter(|c| c.end() > start && c.start < limit)
            .map(|c| (c.start, c.end()))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (a, b) in spans.into_iter().chain([(limit, limit)]) {
            if a - cursor >= 0.01 {
                track.clips.push(Clip::new("MIDI take", cursor, a - cursor));
            }
            cursor = cursor.max(b);
        }
        let mut first = None;
        let mut target = |b: f32| {
            let i = track
                .clips
                .iter()
                .position(|c| c.start <= b && b < c.end())
                .or_else(|| {
                    track
                        .clips
                        .iter()
                        .position(|c| c.start > b && c.start - b < 0.01)
                });
            if first.is_none() {
                first = i;
            }
            i
        };
        let notes: Vec<_> = self
            .notes
            .into_iter()
            .filter_map(|n| target(start + n.start).map(|i| (i, n)))
            .collect();
        let points: Vec<_> = self
            .controls
            .into_iter()
            .filter_map(|q| target((start + q.beat).min(limit.next_down())).map(|i| (i, q)))
            .collect();
        for (i, mut n) in notes {
            let c = &mut track.clips[i];
            n.start = (start + n.start - c.start).clamp(0., c.length.next_down());
            c.notes.push(n);
        }
        let mut touched = std::collections::BTreeSet::new();
        for (i, mut q) in points {
            let c = &mut track.clips[i];
            q.beat = (start + q.beat - c.start).clamp(0., c.length.next_down());
            c.controls.push(q);
            touched.insert(i);
        }
        for i in touched {
            track.clips[i]
                .controls
                .sort_by(|a, b| a.beat.total_cmp(&b.beat));
        }
        first
    }
}

#[derive(Default)]
pub(super) struct InputState {
    open: bool,
    /// The computer's keys play notes too.
    typing: bool,
    typed: std::collections::BTreeSet<u8>,
    /// Octaves the letter keys are moved from middle C.
    octave: i32,
    /// How hard the letter keys play, once chosen here.
    velocity: Option<u8>,
    replace: bool,
    quantize: bool,
    count: u32,
    notice: String,
    performance: Performance,
    start: f32,
    recording: bool,
    counting: bool,
    /// Start at once instead of showing the options.
    direct: bool,
    /// The song was already playing and goes on playing.
    joined: bool,
}
impl InputState {
    /// Notes from the letter keys, in the order they were pressed.
    fn typing(&mut self, ctx: &Context, velocity: u8) -> Vec<plugged::Touched> {
        use Key::*;
        const KEYS: [Key; 16] = [A, W, S, E, D, F, T, G, Y, H, U, J, K, O, L, P];
        let mut out = vec![];
        ctx.input(|input| {
            for event in &input.events {
                if let Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                {
                    if let Some(i) = KEYS.iter().position(|k| k == key) {
                        let pitch = 60 + 12 * self.octave + i as i32;
                        let Some(pitch) = u8::try_from(pitch).ok().filter(|p| *p < 128) else {
                            continue;
                        };
                        if *pressed && self.typing {
                            self.typed.insert(pitch);
                            let hit = self.velocity.unwrap_or(velocity);
                            out.push([144, pitch, hit]);
                        } else if !pressed && self.typed.remove(&pitch) {
                            out.push([128, pitch, 0]);
                        }
                    } else if *pressed && self.typing && modifiers.is_none() {
                        match key {
                            Z | X => {
                                self.release_typed(&mut out);
                                let by = if *key == Z { -1 } else { 1 };
                                self.octave = (self.octave + by).clamp(-5, 5);
                            }
                            C | V => {
                                let by = if *key == C { -10 } else { 10 };
                                let now = i16::from(self.velocity.unwrap_or(velocity));
                                self.velocity = Some((now + by).clamp(1, 127) as u8);
                            }
                            _ => {}
                        }
                    }
                }
            }
            if !input.focused {
                self.release_typed(&mut out);
            }
        });
        out.into_iter().map(|m| (Instant::now(), m)).collect()
    }
    /// Which letters play what.
    fn letters(&self, velocity: u8) -> String {
        let low = (60 + 12 * self.octave).clamp(0, 127) as u8;
        format!(
            "A plays {}   ·   Z X change octave   ·   C V velocity {}",
            crate::model::pitch_name(low),
            self.velocity.unwrap_or(velocity)
        )
    }
    fn release_typed(&mut self, out: &mut Vec<[u8; 3]>) {
        let held = std::mem::take(&mut self.typed);
        out.extend(held.into_iter().map(|p| [128, p, 0]));
    }
}

/// How many beats before the start a note still counts as the first.
const EARLY: f32 = 0.25;

/// Whether the count-in has been heard to its end.
fn counted(sounding: Option<(f32, f64)>, clock: &Clock, start: f32) -> bool {
    sounding.is_some_and(|(beat, since)| {
        clock.seconds(f64::from(beat)) + since >= clock.seconds(f64::from(start))
    })
}
#[test]
fn a_count_in_at_bar_1_waits_for_the_device() {
    let clock = Project::default().clock();
    // Before the device plays there is no position, though the playhead is at 0.
    assert!(!counted(None, &clock, 0.));
    assert!(!counted(Some((-4., 0.)), &clock, 0.));
    assert!(!counted(Some((-0.1, 0.)), &clock, 0.) && counted(Some((0., 0.)), &clock, 0.));
}

impl InputState {
    /// Counting in or recording.
    pub(super) fn running(&self) -> bool {
        self.counting || self.recording
    }
}

impl Studio {
    /// The selected track can be played, so Record means its notes.
    pub(in crate::studio) fn plays_notes(&self) -> bool {
        audio::instrument(&self.project, self.track).is_some()
    }
    pub(in crate::studio) fn open_midi(&mut self) {
        if self.can_record() {
            self.set_up_midi(false, false);
        }
    }
    pub(super) fn set_up_midi(&mut self, direct: bool, joined: bool) {
        if !self.plays_notes() {
            let ready = |t: &Track| !t.bus && t.sound != Sound::Audio && t.frozen.is_none();
            match self.project.tracks.iter().position(ready) {
                Some(i) => self.select(i, None),
                None => self.add_track(Sound::Keys),
            }
        }
        if !self.plays_notes() || self.beat > MAX_BEATS - 0.01 {
            self.error = Some(
                "Choose an unfrozen instrument track and leave room after the playhead.".into(),
            );
            return;
        }
        self.scrubbing = None;
        if !joined {
            self.playing = false;
            self.play_origin = self.beat;
            self.sync();
        }
        let prefs = self.producer.studio_prefs().record;
        self.recording.open = true;
        self.recording.midi = InputState {
            open: true,
            typing: true,
            start: self.beat,
            count: prefs.count,
            replace: prefs.replace,
            quantize: prefs.quantize,
            octave: prefs.octave,
            velocity: prefs.velocity,
            direct,
            joined,
            ..Default::default()
        };
        if self.capture.is_some() || cfg!(test) {
            self.plugged.example();
        } else if let Err(e) = self.plugged.ready(&self.project, self.track) {
            self.recording.midi.notice = e.to_string();
        }
    }
    fn remember_midi(&mut self, m: &InputState) {
        let mut prefs = self.producer.studio_prefs();
        let to = &mut prefs.record;
        (to.notes, to.keys) = (true, true);
        (to.count, to.replace, to.quantize) = (m.count, m.replace, m.quantize);
        (to.octave, to.velocity) = (m.octave, m.velocity);
        self.producer.set_studio_prefs(prefs);
    }
    pub(super) fn midi_ui(&mut self, ctx: &Context) -> bool {
        if !self.recording.midi.open {
            return false;
        }
        let mut m = std::mem::take(&mut self.recording.midi);
        ctx.request_repaint_after(Duration::from_millis(if m.running() { 8 } else { 100 }));
        let mut events = std::mem::take(&mut self.plugged.fresh);
        let velocity = (self.velocity * 127.).round().clamp(1., 127.) as u8;
        for typed in m.typing(ctx, velocity) {
            self.plugged.play(typed.1);
            events.push(typed);
        }
        let clock = self.project.clock();
        let sounding = self
            .player
            .as_ref()
            .and_then(audio::Player::audible_position);
        let (beat, since) = sounding.unwrap_or((self.beat, 0.));
        let heard = clock.seconds(f64::from(beat)) + since;
        if m.counting && !self.playing {
            m.counting = false;
            m.notice = self.error.take().unwrap_or_default();
        }
        // Nothing has sounded while the device starts, so the count is not over.
        if m.counting && counted(sounding, &clock, m.start) {
            m.counting = false;
            m.recording = true;
        }
        if m.running() && !events.is_empty() {
            // A key belongs to the beat that could be heard when it went down.
            for (time, message) in events {
                let b = clock.beat(heard - time.elapsed().as_secs_f64()) as f32;
                // A first note played a touch early is part of the take.
                if b < m.start - EARLY {
                    continue;
                }
                m.performance.feed(
                    &message,
                    (b - m.start).max(0.),
                    (m.quantize && self.snap != Snap::OFF).then_some(self.snap.step()),
                );
            }
        }
        let mut close = false;
        let mut save = false;
        let mut audio = false;
        let mut begin = std::mem::take(&mut m.direct);
        // Pressing Record again lets a song that was playing play on.
        let mut onward = false;
        let idle = !m.running() && !begin;
        let (top, popup);
        if idle {
            let prefs = self.producer.studio_prefs().record;
            let first = !prefs.notes && prefs.direct;
            let place = format!("Start   {}", self.project.meter.place(m.start));
            let (shown, away) = options(ctx, "Record notes", &place, |ui| {
                audio = source_switch(ui, true);
                self.midi_page(ui, &mut m, velocity, first);
                settle(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let record = InkButton::new(RichText::new("Record").strong().color(BASE));
                    begin = ui.add(record.branded()).clicked();
                    close = ui.ink_button("Cancel").clicked();
                });
            });
            close |= away;
            (top, popup) = (shown.is_top_modal, shown.any_popup_open);
        } else {
            let shown = running(ctx, |ui| {
                if !m.notice.is_empty() {
                    ui.label(RichText::new(&m.notice).size(13.).color(AMBER));
                }
                ui.horizontal(|ui| {
                    if m.counting {
                        let unit = self.project.meter.signature_at(m.start).unit();
                        let left = ((m.start - beat) / unit).ceil().max(1.);
                        lamp(ui, "Count-in", &format!("{left:.0}"));
                    } else {
                        lamp(ui, "Recording notes", &self.project.meter.place(self.beat));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if m.recording {
                            save = primary(ui, "Stop & keep").clicked();
                        }
                        let away = if m.recording { "Discard" } else { "Cancel" };
                        close = ui.ink_button(away).clicked();
                        let played = match m.performance.notes.len() {
                            0 => "Play. Space keeps the take.".into(),
                            n => units::count(n, "note"),
                        };
                        label(ui, &played);
                    });
                });
                if m.typing && !self.plugged.any() {
                    label(ui, &m.letters(velocity));
                }
            });
            (top, popup) = (shown.is_top_modal, shown.any_popup_open);
            if let Some(again) = self.stop_pressed(ctx) {
                if m.recording {
                    (save, onward) = (true, again);
                } else {
                    close = true;
                }
            }
            save |= m.recording && !self.playing;
        }
        close |= !m.recording && top && !popup && ctx.input(|i| i.key_pressed(Key::Escape));
        if begin && m.joined && self.playing {
            self.remember_midi(&m);
            m.start = self.beat;
            m.recording = true;
            self.play_through();
        } else if begin {
            self.remember_midi(&m);
            m.joined = false;
            self.open_player();
            if let Some(player) = &self.player {
                let mut backing = self.project.clone();
                backing.repeat = false;
                let count = audio::CountIn {
                    start: m.start,
                    bars: m.count,
                };
                let sound = self.metronome;
                player.click(if sound.on { sound.level } else { 0. }, sound.level);
                player.record_along(backing, count);
                self.playing = true;
                m.recording = m.count == 0;
                m.counting = !m.recording;
            } else {
                m.notice = self.error.take().unwrap_or_default();
            }
        }
        if save || close || audio {
            for &pitch in &m.typed {
                self.plugged.play([128, pitch, 0]);
            }
            let end = self.beat.max(m.start);
            self.recording.open = false;
            m.open = false;
            (m.counting, m.recording) = (false, false);
            if save
                && let Some(j) = std::mem::take(&mut m.performance).commit(
                    &mut self.project.tracks[self.track],
                    m.start,
                    end,
                    m.replace,
                )
            {
                self.select(self.track, Some(j));
                self.dock = Dock::Editor;
                self.status = "Recorded the notes".into();
            }
            if m.joined {
                // Without the take, the song plays on.
                self.part_from_song(onward || !save);
            } else {
                self.playing = false;
                self.sync();
            }
        }
        // The choices stay for the next take.
        self.recording.midi = m;
        if audio {
            self.open_recording();
        }
        true
    }
    /// The options, in the order of the audio page.
    fn midi_page(&mut self, ui: &mut Ui, m: &mut InputState, velocity: u8, first: bool) {
        if self.plugged.any() {
            self.devices(ui);
        } else {
            ui.allocate_ui(vec2(WIDTH, 32.), |ui| {
                ui.set_min_height(32.);
                self.devices(ui);
            });
        }
        ui.horizontal(|ui| {
            ui.set_min_height(32.);
            ui.label("Record into");
            let name = self.project.tracks[self.track].name.clone();
            let mut to = None;
            ui.ink_menu_button(name, |ui| {
                for (i, t) in self.project.tracks.iter().enumerate() {
                    if audio::instrument(&self.project, i).is_some()
                        && ui.ink_button(&t.name).clicked()
                    {
                        to = Some(i);
                        ui.close();
                    }
                }
            });
            if let Some(i) = to {
                self.select(i, None);
                if let Err(e) = self.plugged.ready(&self.project, i) {
                    m.notice = e.to_string();
                }
            }
        })
        .response
        .grouped("Record into");
        count_in(ui, &mut m.count);
        ui.horizontal(|ui| {
            ui.label("Notes already there");
            for (replace, label) in [(false, "Keep"), (true, "Replace")] {
                if choice_key(ui, label, m.replace == replace).clicked() {
                    m.replace = replace;
                }
            }
        })
        .response
        .grouped("Notes already there");
        let mut off = false;
        let on = self.snap != Snap::OFF;
        let quantize = if on { &mut m.quantize } else { &mut off };
        let snap = format!("Snap to the grid · {}", self.snap.label());
        ui.add_enabled(on, switch(quantize, &snap, MINT))
            .on_disabled_hover_text("The editor grid is off");
        ui.add(switch(&mut m.typing, "Play with the computer keys", MINT));
        if m.typing {
            label(ui, &m.letters(velocity));
        }
        if !m.notice.is_empty() {
            ui.label(RichText::new(&m.notice).size(13.).color(AMBER));
        } else if first {
            label(
                ui,
                "Next time Record starts right away. Right-click it for these options.",
            );
        }
    }
    /// What is plugged in, or how to get it here.
    fn devices(&self, ui: &mut Ui) {
        let k = &self.plugged;
        for name in &k.names {
            ui.horizontal(|ui| {
                ui.set_min_height(32.);
                let (r, _) = ui.allocate_exact_size(vec2(12., 18.), Sense::hover());
                // It flashes with every note, as in Settings.
                let lit = if k.lit() { FG } else { MINT };
                ui.painter().circle_filled(r.center(), 4., lit);
                ui.add(egui::Label::new(name).truncate())
                    .on_hover_text(name);
            });
        }
        for name in &k.busy {
            label(ui, &format!("{name} is in use by another program."));
        }
        if let Some(why) = k.refusal() {
            ui.colored_label(AMBER, why);
        } else if !k.any() {
            label(
                ui,
                "Plug in a keyboard or pads. They connect by themselves.",
            );
        }
    }
}

#[test]
fn messages_share_timing_and_finish_held_notes() {
    let mut take = Performance::default();
    take.feed(&[144, 60, 80], 0.12, Some(0.25));
    take.feed(&[160, 60, 64], 0.15, None);
    take.feed(&[176, 64, 127], 0.2, None);
    take.feed(&[224, 0, 96], 0.3, None);
    take.feed(&[208, 100], 0.35, None);
    take.feed(&[176, 74, 40], 0.4, None);
    take.feed(&[144, 60, 0], 0.49, Some(0.25));
    take.feed(&[145, 65, 127], 0.75, None);
    let mut t = Track::new("Keys", Sound::Keys);
    let mut c = Clip::new("Original", 1., 4.);
    c.add(60, 0., 1., 1.);
    c.add(61, 1., 1., 1.);
    t.clips.push(c);
    assert_eq!(take.commit(&mut t, 2., 3., true), Some(0));
    assert_eq!(t.clips.len(), 1);
    let c = &t.clips[0];
    assert_eq!(c.notes.len(), 3);
    assert_eq!(c.notes[1].start, 1.);
    assert!((c.notes[1].duration - 0.37).abs() < 1e-6);
    assert_eq!(c.notes[1].velocity, 80. / 127.);
    assert_eq!(c.notes[1].expression.pressure, 64. / 127.);
    assert_eq!(c.notes[2].duration, 0.25);
    assert_eq!(c.controls[1].value, 1.);
    assert_eq!(c.controls[3].control, Control::Cc(74));
}

#[test]
fn overdub_preserves_notes() {
    let mut s = InputState::default();
    let mut t = Track::new("Keys", Sound::Keys);
    let mut c = Clip::new("Verse", 1., 2.);
    c.add(62, 0., 1., 1.);
    t.clips.push(c);
    s.performance.feed(&[144, 64, 90], 0.5, None);
    s.performance.feed(&[144, 65, 90], 2.5, None);
    s.performance.commit(&mut t, 1., 4., false);
    assert_eq!(t.clips[0].notes.len(), 2);
    assert_eq!(t.clips[1].start, 3.);
    assert_eq!(t.clips[1].notes[0].start, 0.5);
}

#[test]
fn snapping_keeps_the_played_length() {
    let mut take = Performance::default();
    let grid = Some(0.25);
    take.feed(&[144, 60, 80], 0.1, grid);
    take.feed(&[128, 60, 0], 0.12, grid);
    assert_eq!(take.notes[0].start, 0.);
    assert!((take.notes[0].duration - 0.02).abs() < 1e-6);
}

#[test]
fn snapped_repeats_never_overlap() {
    let mut take = Performance::default();
    let grid = Some(0.25);
    for (on, off, hit) in [(0.12, 0.60, 60), (0.62, 0.70, 90), (0.88, 0.95, 50)] {
        take.feed(&[144, 62, hit], on, grid);
        take.feed(&[128, 62, 0], off, grid);
    }
    let n = &take.notes;
    assert_eq!(n.len(), 3);
    for pair in n.windows(2) {
        assert!(pair[0].start + pair[0].duration <= pair[1].start + 1e-6);
    }
    // Two strikes on one line leave the louder.
    take.feed(&[144, 62, 100], 1.02, grid);
    take.feed(&[128, 62, 0], 1.04, grid);
    assert_eq!(take.notes.len(), 3);
    assert_eq!(take.notes[2].velocity, 100. / 127.);
}

#[test]
fn letter_keys_shift_octave_and_velocity() {
    let mut s = InputState {
        typing: true,
        ..Default::default()
    };
    let ctx = Context::default();
    let mut press = |key, pressed| {
        let input = RawInput {
            focused: true,
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut out = vec![];
        let _ = ctx.run(input, |ctx| {
            out.extend(s.typing(ctx, 97).into_iter().map(|x| x.1));
        });
        out
    };
    assert_eq!(press(Key::A, true), [[144, 60, 97]]);
    // Moving the octave lets go of what is held.
    assert_eq!(press(Key::X, true), [[128, 60, 0]]);
    assert!(press(Key::A, false).is_empty());
    press(Key::V, true);
    assert_eq!(press(Key::A, true), [[144, 72, 107]]);
    press(Key::A, false);
    for _ in 0..12 {
        press(Key::X, true);
        press(Key::X, false);
    }
    assert_eq!(press(Key::A, true), [[144, 120, 107]]);
    assert!(press(Key::P, true).is_empty());
}
