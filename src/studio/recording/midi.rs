//! Channel messages from midir and the typing keyboard share one timestamped path.
use super::*;
use crate::model::Control;
use midir::{MidiInput, MidiInputConnection};
use std::{collections::BTreeMap, time::Instant};

#[derive(Default)]
struct Performance {
    held: BTreeMap<(u8, u8), usize>,
    notes: Vec<Note>,
    controls: Vec<ControlPoint>,
}
impl Performance {
    fn release(&mut self, key: (u8, u8), beat: f32) {
        if let Some(i) = self.held.remove(&key) {
            let n = &mut self.notes[i];
            n.duration = (beat - n.start).max(MIN_NOTE_BEATS);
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
                let time = grid.map_or(beat, |g| (beat / g).round() * g);
                self.release(key, time);
                if kind == 9 && b != 0 && self.notes.len() < 100_000 {
                    self.held.insert(key, self.notes.len());
                    self.notes.push(Note::new(a, time, MIN_NOTE_BEATS, unit(b)));
                }
                return;
            }
            10 => {
                if let Some(&i) = self.held.get(&key) {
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

struct Port {
    name: String,
    _connection: MidiInputConnection<()>,
    rx: Receiver<(Instant, [u8; 3])>,
}
#[derive(Default)]
pub(super) struct InputState {
    open: bool,
    keyboard: bool,
    replace: bool,
    quantize: bool,
    count: u8,
    tick: u8,
    sustained: BTreeMap<(u8, u8), usize>,
    pedal: bool,
    ports: Vec<String>,
    port: Option<Port>,
    scan: f64,
    notice: String,
    performance: Performance,
    monitor: Performance,
    start: f32,
    recording: bool,
    deadline: Option<f64>,
    monitor_player: Option<audio::Player>,
    sounding: bool,
}
impl InputState {
    fn scan(&mut self) {
        self.ports.clear();
        match MidiInput::new("Vibe") {
            Ok(input) => {
                self.ports = input
                    .ports()
                    .iter()
                    .map(|p| input.port_name(p).unwrap_or_default())
                    .collect();
            }
            Err(e) => self.notice = e.to_string(),
        }
        if self
            .port
            .as_ref()
            .is_some_and(|p| !self.ports.contains(&p.name))
        {
            self.port = None;
            self.notice = "MIDI input disconnected. Choose a device to reconnect.".into();
            self.monitor_player = None;
            self.monitor = Default::default();
            self.sustained.clear();
            self.pedal = false;
        }
    }
    fn connect(&mut self, index: usize, ctx: Context) -> anyhow::Result<()> {
        self.port = None;
        self.monitor_player = None;
        self.sounding = false;
        self.monitor = Default::default();
        self.pedal = false;
        self.sustained.clear();
        let input = MidiInput::new("Vibe")?;
        let ports = input.ports();
        let port = ports
            .get(index)
            .ok_or_else(|| anyhow::anyhow!("Input disconnected"))?;
        let name = input.port_name(port)?;
        let (tx, rx) = mpsc::sync_channel(4096);
        let connection = input
            .connect(
                port,
                "Vibe MIDI",
                move |_, msg, _| {
                    if msg.len() < 2 || msg[0] >= 0xf0 {
                        return;
                    }
                    let _ = tx.try_send((
                        Instant::now(),
                        [msg[0], msg[1], msg.get(2).copied().unwrap_or(0)],
                    ));
                    ctx.request_repaint();
                },
                (),
            )
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        self.port = Some(Port {
            name,
            _connection: connection,
            rx,
        });
        self.notice.clear();
        Ok(())
    }
    fn monitor_event(&mut self, msg: [u8; 3]) {
        let key = (msg[0] & 15, msg[1]);
        match msg[0] >> 4 {
            11 if msg[1] == 64 => {
                self.pedal = msg[2] >= 64;
                if !self.pedal {
                    self.sustained.clear();
                }
            }
            9 if msg[2] > 0 => {
                self.sustained.remove(&key);
            }
            8 | 9 if self.pedal => {
                if let Some(&i) = self.monitor.held.get(&key) {
                    self.sustained.insert(key, i);
                }
            }
            _ => {}
        }
        let beat = self
            .monitor_player
            .as_ref()
            .filter(|_| self.sounding)
            .map_or(0., |player| player.status().0);
        self.monitor.feed(&msg, beat, None);
    }
    fn listen(&mut self, p: &Project, i: usize) {
        if self.monitor_player.is_none() {
            match audio::Player::open() {
                Ok(player) => self.monitor_player = Some(player),
                Err(e) => {
                    self.notice = e.to_string();
                    return;
                }
            }
        }
        let player = self.monitor_player.as_ref().unwrap();
        let (head, _, ended, _) = player.status();
        let continuing = self.sounding && !ended && head < MAX_BEATS - 1.;
        let mut track = p.tracks[i].clone();
        track.routing = Default::default();
        track.mute = false;
        track.solo = false;
        let mut clip = Clip::new("Monitor", 0., MAX_BEATS);
        for &index in self.monitor.held.values().chain(self.sustained.values()) {
            let n = &mut self.monitor.notes[index];
            if !continuing {
                n.start = 0.;
            }
            n.duration = MAX_BEATS - n.start;
            clip.notes.push(*n);
        }
        let mut values = BTreeMap::new();
        for q in &self.monitor.controls {
            values.insert(q.control, q.value);
        }
        for (control, value) in values {
            clip.controls.push(ControlPoint {
                control,
                value,
                beat: 0.,
                glide: false,
            });
        }
        self.monitor.controls = clip.controls.to_vec();
        let active = !clip.notes.is_empty();
        track.clips = vec![clip].into();
        let preview = Project {
            tracks: vec![track],
            samples: p.samples.clone(),
            master_db: p.master_db,
            ..Default::default()
        };
        if active && continuing {
            player.refresh(&preview, head, false);
        } else {
            player.update(&preview, 0., active);
        }
        self.sounding = active;
        if !active {
            self.monitor.notes.clear();
        }
    }
}

impl Studio {
    pub(in crate::studio) fn open_midi(&mut self) {
        if !self
            .project
            .tracks
            .get(self.track)
            .is_some_and(|t| !t.bus && t.sound != Sound::Audio && t.frozen.is_none())
            || self.beat > MAX_BEATS - 0.01
        {
            self.error = Some(
                "Choose an unfrozen instrument track and leave room after the playhead.".into(),
            );
            return;
        }
        self.auditioning = false;
        self.scrubbing = None;
        self.playing = false;
        self.sync();
        self.recording.open = true;
        let m = &mut self.recording.midi;
        *m = InputState {
            open: true,
            keyboard: true,
            start: self.beat,
            ..Default::default()
        };
        if self.capture.is_some() || cfg!(test) {
            m.ports = vec![
                "Studio controller with a very long device name 001".into(),
                "USB piano".into(),
            ];
        } else {
            m.scan();
        }
    }
    pub(super) fn midi_ui(&mut self, ctx: &Context) -> bool {
        if !self.recording.midi.open {
            return false;
        }
        let mut m = std::mem::take(&mut self.recording.midi);
        let now = ctx.input(|i| i.time);
        ctx.request_repaint_after(Duration::from_millis(
            if m.recording || m.deadline.is_some() {
                8
            } else {
                100
            },
        ));
        if now >= m.scan {
            m.scan = now + 1.;
            if m.port.is_some() {
                m.scan();
                if m.port.is_none() {
                    m.performance.finish((self.beat - m.start).max(0.));
                }
            }
        }
        let mut events: Vec<_> = m
            .port
            .as_ref()
            .map(|p| p.rx.try_iter().collect())
            .unwrap_or_default();
        if m.keyboard {
            use Key::*;
            let keys = [A, W, S, E, D, F, T, G, Y, H, U, J, K, O, L, P];
            ctx.input(|input| {
                for ev in &input.events {
                    if let Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        ..
                    } = ev
                        && let Some(i) = keys.iter().position(|k| k == key)
                    {
                        events.push((
                            Instant::now(),
                            [if *pressed { 144 } else { 128 }, 60 + i as u8, 100],
                        ));
                    }
                }
                if !input.focused {
                    for &(_, pitch) in m.monitor.held.keys() {
                        events.push((Instant::now(), [128, pitch, 0]));
                    }
                }
            });
        }
        if !events.is_empty() {
            let clock = self.project.clock();
            let head = self.player.as_ref().map_or(self.beat, |p| p.status().0);
            for (time, msg) in events {
                m.monitor_event(msg);
                if m.recording {
                    let b = clock.beat(clock.seconds(head as f64) - time.elapsed().as_secs_f64())
                        as f32;
                    m.performance.feed(
                        &msg,
                        (b - m.start).max(0.),
                        m.quantize.then_some(self.snap),
                    );
                }
            }
            m.listen(&self.project, self.track);
        }
        let mut close = false;
        let mut save = false;
        Modal::new("midi input".into())
            .frame(Frame::window(&ctx.style()).fill(PANEL).inner_margin(18.))
            .show(ctx, |ui| {
                ui.set_width(380.);
                ui.heading(format!("MIDI  ·  {}", self.project.tracks[self.track].name));
                ui.label(format!(
                    "From {}   /   {} notes",
                    self.project.meter.position(m.start),
                    m.performance.notes.len()
                ));
                ui.separator();
                ui.horizontal(|ui| {
                    let picker = ui.add_sized(
                        [265., 27.],
                        InkButton::new(
                            m.port
                                .as_ref()
                                .map_or("Choose MIDI input", |p| p.name.as_str())
                                .to_owned(),
                        )
                        .truncate()
                        .dropdown(),
                    );
                    if self.capture_target("midi-input") {
                        Popup::open_id(ctx, Popup::default_response_id(&picker));
                    }
                    Popup::menu(&picker).show(|ui| {
                        if ui
                            .add_enabled(m.port.is_some(), InkButton::new("Disconnect"))
                            .clicked()
                        {
                            m.port = None;
                            m.monitor_player = None;
                            m.monitor = Default::default();
                            m.sustained.clear();
                            m.pedal = false;
                            m.performance.finish((self.beat - m.start).max(0.));
                            ui.close();
                        }
                        for i in 0..m.ports.len() {
                            if ui
                                .add(InkButton::new(&m.ports[i]).truncate())
                                .on_hover_text(&m.ports[i])
                                .clicked()
                            {
                                m.performance.finish((self.beat - m.start).max(0.));
                                if let Err(e) = m.connect(i, ctx.clone()) {
                                    m.notice = e.to_string();
                                }
                                ui.close();
                            }
                        }
                    });
                    if ui.ink_button("Refresh").clicked() {
                        m.scan();
                    }
                });
                ui.add_enabled_ui(!m.recording && m.deadline.is_none(), |ui| {
                    ui.checkbox(
                        &mut m.keyboard,
                        "Computer piano   A W S E D F T G Y H U J K O L P",
                    );
                    ui.horizontal(|ui| {
                        ui.ink_selectable_value(&mut m.replace, false, "Overdub");
                        ui.ink_selectable_value(&mut m.replace, true, "Replace");
                        ui.checkbox(&mut m.quantize, format!("Snap · {} beats", self.snap));
                    });
                    ui.add(
                        DragValue::new(&mut m.count)
                            .range(0..=8)
                            .prefix("Count-in beats  "),
                    );
                });
                if !m.notice.is_empty() {
                    ui.label(&m.notice);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if m.recording {
                        save = ui.ink_button("Stop and keep").clicked()
                            || ctx.input(|i| i.key_pressed(Key::Space))
                            || !self.playing;
                        ui.label(self.project.meter.position(self.beat));
                    } else if let Some(deadline) = m.deadline {
                        ui.label(format!("Ready in {:.1} s", (deadline - now).max(0.)));
                    } else if ui.ink_button("Record MIDI").clicked() {
                        m.deadline = Some(
                            now + 60. * m.count as f64
                                / self.project.clock().bpm_at(m.start as f64),
                        );
                    }
                    close = ui
                        .ink_button(if m.recording { "Discard" } else { "Cancel" })
                        .clicked();
                });
            });
        if let Some(deadline) = m.deadline
            && now < deadline
        {
            let remaining =
                ((deadline - now) * self.project.clock().bpm_at(m.start as f64) / 60.).ceil() as u8;
            if m.tick != remaining {
                m.tick = remaining;
                self.open_player();
                if let Some(player) = &self.player {
                    player.feedback(audio::Feedback::Tick, 0.7);
                }
            }
        }
        if m.deadline.is_some_and(|t| now >= t) {
            m.deadline = None;
            self.open_player();
            if let Some(player) = &self.player {
                let mut backing = self.project.clone();
                backing.repeat = false;
                backing.tracks[self.track].clips.push(Clip::new(
                    "Recording",
                    m.start,
                    MAX_BEATS - m.start,
                ));
                player.update(&backing, m.start, true);
                self.playing = true;
                m.recording = true;
            } else {
                m.notice = self.error.take().unwrap_or_default();
            }
        }
        if save || close {
            self.playing = false;
            self.sync();
            self.recording.open = false;
            if save
                && let Some(j) = m.performance.commit(
                    &mut self.project.tracks[self.track],
                    m.start,
                    self.beat.max(m.start),
                    m.replace,
                )
            {
                self.select(self.track, Some(j));
                self.dock = Dock::Editor;
                self.status = "Recorded MIDI".into();
            }
        } else {
            self.recording.midi = m;
        }
        true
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
    assert_eq!(c.notes[1].duration, 0.5);
    assert_eq!(c.notes[1].velocity, 80. / 127.);
    assert_eq!(c.notes[1].expression.pressure, 64. / 127.);
    assert_eq!(c.notes[2].duration, 0.25);
    assert_eq!(c.controls[1].value, 1.);
    assert_eq!(c.controls[3].control, Control::Cc(74));
}

#[test]
fn overdub_preserves_notes_and_pedal_holds_monitor() {
    let mut s = InputState::default();
    for msg in [[144, 60, 90], [176, 64, 127], [128, 60, 0]] {
        s.monitor_event(msg);
    }
    assert_eq!(s.sustained.len(), 1);
    s.monitor_event([176, 64, 0]);
    assert!(s.sustained.is_empty());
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
