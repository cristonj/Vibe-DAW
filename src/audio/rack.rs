//! Plug-ins live in the same channel on playback, audition and export. Build
//! instances and edit lists on the score compiler. The device callback never
//! calls plug-in code. A block is computed ahead only for tracks with inserts.
use super::*;
use crate::plugins::{self, Bends, QUANTUM, Slot};
use vst3_host::{
    AudioBuffers, MidiChannel, MidiEvent, NoteExpressionType, NoteId, Plugin, TransportPosition,
};

/// Something a plug-in's instrument is told besides its notes.
pub(super) enum Signal {
    Midi(MidiEvent),
    /// Pitch of the whole channel in semitones. Only the route knows how far a wheel reaches.
    Bend(f32),
}
/// A note's own expression, and the slide into it.
#[derive(Clone, Copy)]
pub(super) struct Touch {
    pub expression: Expression,
    pub interval: f32,
}
impl Touch {
    pub(super) fn matters(&self) -> bool {
        let (e, plain) = (self.expression, Expression::default());
        self.moves()
            || e.bend_from != 0.
            || (e.pan, e.timbre, e.pressure) != (plain.pan, plain.timbre, plain.pressure)
    }
    fn moves(&self) -> bool {
        self.interval != 0. || self.expression.bend_from != self.expression.bend_to
    }
    /// Semitones away from the key, partway through the note.
    fn bend(&self, progress: f32) -> f32 {
        let e = &self.expression;
        e.bend_from + (e.bend_to - e.bend_from) * progress + e.slide(self.interval, progress)
    }
}

pub(super) fn controls(
    events: &mut Vec<Event>,
    c: &Clip,
    index: &performance::Index,
    frame: &impl Fn(f32) -> u64,
) {
    use crate::model::Control::*;
    // About 5 ms at 120 BPM, finer than a wheel can be heard to step.
    index.steps(c, 0.01, |control, beat, value| {
        let channel = MidiChannel::Ch1;
        let byte = (value * 127.).round() as u8;
        let signal = match control {
            PitchBend => Signal::Bend(value),
            Pressure => Signal::Midi(MidiEvent::ChannelAftertouch {
                channel,
                pressure: byte,
            }),
            kind => Signal::Midi(MidiEvent::ControlChange {
                channel,
                controller: match kind {
                    Modulation => 1,
                    Expression => 11,
                    Sustain => 64,
                    Cc(n) => n,
                    _ => unreachable!(),
                },
                value: byte,
            }),
        };
        let beat = c.start + beat;
        let start = frame(beat);
        events.push(Event {
            start,
            end: start + 1,
            beat,
            midi: Some(signal),
            touch: None,
            performance: None,
            velocity: 0.,
            pitch: 0,
            hz: 0.,
            through: 0,
            recording: None,
        });
    });
}

/// How an instrument is told about the pitch of one note.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    /// VST 3 note expression, as far as the plug-in offers it.
    Note { pan: bool, timbre: bool },
    /// The pitch wheel, which bends every sounding note this many semitones at most.
    Wheel(f32),
    /// A channel per note.
    Mpe,
}
impl Route {
    fn of(slot: &Slot, plugin: &Plugin) -> Self {
        match slot.bends {
            Bends::Wheel(range) => Self::Wheel(f32::from(range.clamp(1, 96))),
            Bends::Mpe => Self::Mpe,
            Bends::Auto => {
                let offered = plugin.note_expressions().unwrap_or_default();
                let has = |kind| offered.iter().any(|e| e.kind == kind);
                if has(NoteExpressionType::Tuning) {
                    Self::Note {
                        pan: has(NoteExpressionType::Pan),
                        timbre: has(NoteExpressionType::Brightness),
                    }
                } else {
                    Self::Wheel(f32::from(plugins::WHEEL))
                }
            }
        }
    }
}

struct Stage {
    plugin: Plugin,
    route: Route,
    buffers: AudioBuffers,
    slot: Slot,
    index: usize,
    /// Edits made between blocks. They wait here because whoever installs them
    /// may not call the plug-in.
    edits: Vec<(u32, f64)>,
}
impl Stage {
    fn new(slot: &Slot, index: usize, rate: u32, bpm: f32) -> Result<Self> {
        let mut plugin = plugins::open(slot, rate)?;
        let route = Route::of(slot, &plugin);
        plugin.set_tempo(bpm as f64)?;
        plugin.set_playing(true)?;
        plugin.start_processing()?;
        Ok(Self {
            plugin,
            route,
            slot: slot.clone(),
            index,
            buffers: AudioBuffers::new(
                if slot.instrument { 0 } else { 2 },
                2,
                QUANTUM,
                rate as f64,
            ),
            edits: Vec::with_capacity(512),
        })
    }
    fn edit(&mut self, id: u32, value: f64) {
        if let Some(e) = self.edits.iter_mut().find(|e| e.0 == id) {
            e.1 = value;
        } else if self.edits.len() < self.edits.capacity() {
            self.edits.push((id, value));
        }
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.plugin.stop_processing();
    }
}

/// Pitch is laid down this often, in frames.
const STEP: u64 = 32;
struct Voice {
    pitch: u8,
    start: u64,
    until: u64,
    channel: u8,
    id: Option<NoteId>,
    touch: Option<Touch>,
    /// The last pitch the plug-in was told.
    told: f32,
}
#[derive(Default)]
struct Notes {
    held: Vec<Voice>,
    chase: bool,
    /// The next block starts by cutting off everything that rings.
    hush: bool,
    /// Semitones from the pitch lane, and from the last note struck.
    lane: f32,
    own: f32,
    /// The wheel as last sent.
    wheel: f32,
    /// When each MPE channel was last struck.
    used: [u64; 16],
}

/// What the notes are played on. A test listens in instead.
trait Keys {
    fn on(&mut self, voice: &Voice, velocity: u8, named: bool, at: i32) -> Option<NoteId>;
    fn off(&mut self, voice: &Voice, at: i32);
    fn midi(&mut self, event: MidiEvent, at: i32);
    fn express(&mut self, id: NoteId, kind: NoteExpressionType, value: f64, at: i32);
}
fn midi_channel(n: u8) -> MidiChannel {
    MidiChannel::from_index(n).unwrap_or(MidiChannel::Ch1)
}
impl Keys for Plugin {
    fn on(&mut self, v: &Voice, velocity: u8, named: bool, at: i32) -> Option<NoteId> {
        let channel = midi_channel(v.channel);
        if named {
            return self.note_on_at(channel, v.pitch, velocity, at).ok();
        }
        let note = v.pitch;
        Keys::midi(
            self,
            MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            },
            at,
        );
        None
    }
    fn off(&mut self, v: &Voice, at: i32) {
        match v.id {
            Some(id) => _ = self.note_off_at(id, at),
            None => Keys::midi(
                self,
                MidiEvent::NoteOff {
                    channel: midi_channel(v.channel),
                    note: v.pitch,
                    velocity: 0,
                },
                at,
            ),
        }
    }
    fn midi(&mut self, event: MidiEvent, at: i32) {
        _ = self.send_midi_event_at(event, at);
    }
    fn express(&mut self, id: NoteId, kind: NoteExpressionType, value: f64, at: i32) {
        _ = self.send_note_expression_at(id, kind, value.clamp(0., 1.), at);
    }
}
fn wheel(semitones: f32, range: f32) -> u16 {
    (8192. + 8191. * (semitones / range).clamp(-1., 1.)).round() as u16
}
/// The reach of a member channel in MPE.
const MEMBER: f32 = 48.;

impl Notes {
    fn turn(&mut self, range: f32, at: i32, keys: &mut impl Keys) {
        let bend = self.lane + self.own;
        if bend != self.wheel {
            self.wheel = bend;
            keys.midi(
                MidiEvent::PitchBend {
                    channel: MidiChannel::Ch1,
                    value: wheel(bend, range),
                },
                at,
            );
        }
    }
    /// Tells the plug-in where a sounding note's pitch is now.
    fn steer(lane: f32, v: &mut Voice, route: Route, now: u64, at: i32, keys: &mut impl Keys) {
        let length = v.until.saturating_sub(v.start).max(1) as f32;
        let progress = (now.saturating_sub(v.start) as f32 / length).min(1.);
        let own = v.touch.map_or(0., |t| t.bend(progress));
        match route {
            Route::Note { .. } => {
                if let Some(id) = v.id
                    && own != v.told
                {
                    v.told = own;
                    // Tuning reaches ten octaves either way.
                    let value = 0.5 + f64::from(own) / 240.;
                    keys.express(id, NoteExpressionType::Tuning, value, at);
                }
            }
            Route::Mpe if own + lane != v.told => {
                v.told = own + lane;
                keys.midi(
                    MidiEvent::PitchBend {
                        channel: midi_channel(v.channel),
                        value: wheel(v.told, MEMBER),
                    },
                    at,
                );
            }
            _ => {}
        }
    }
    // Emit note-offs before an attack at the same sample, even when a note
    // spans blocks. A seek also picks up sustains starting before the cursor.
    fn send(&mut self, events: &[Event], start: u64, route: Route, keys: &mut impl Keys) {
        let reach = match route {
            Route::Wheel(range) => range,
            _ => f32::from(plugins::WHEEL),
        };
        if self.chase {
            for v in self.held.drain(..) {
                keys.off(&v, 0);
            }
            // Some synths let released notes ring on through a restart.
            if std::mem::take(&mut self.hush) {
                for n in 0..16 {
                    let all_sound_off = MidiEvent::ControlChange {
                        channel: midi_channel(n),
                        controller: 120,
                        value: 0,
                    };
                    keys.midi(all_sound_off, 0);
                }
            }
            let before = &events[..events.partition_point(|e| e.start < start)];
            self.lane = before
                .iter()
                .rev()
                .find_map(|e| match e.midi {
                    Some(Signal::Bend(b)) => Some(b),
                    _ => None,
                })
                .unwrap_or(0.);
            self.own = 0.;
            // A wheel left turned by what played before must come back.
            self.wheel = f32::NAN;
        }
        for step in (0..QUANTUM as u64).step_by(STEP as usize) {
            let from = start + step;
            let end = from + STEP;
            for v in &mut self.held {
                if v.until > from {
                    Self::steer(self.lane, v, route, from, step as i32, keys);
                }
            }
            if let Route::Wheel(_) = route
                && let Some(v) = self.held.last()
                && v.until > from
                && let Some(t) = v.touch
            {
                let length = (v.until - v.start).max(1) as f32;
                self.own = t.bend((from.saturating_sub(v.start) as f32 / length).min(1.));
            }
            if !matches!(route, Route::Mpe) {
                self.turn(reach, step as i32, keys);
            }
            let first = if self.chase {
                events.partition_point(|e| e.through <= from)
            } else {
                events.partition_point(|e| e.start < from)
            };
            self.chase = false;
            for event in events[first..]
                .iter()
                .take_while(|e| e.start < end)
                .filter(|e| e.end > from)
            {
                self.strike(event, start, from, route, reach, keys);
            }
            self.held.retain(|v| {
                let on = v.until >= end;
                if !on {
                    keys.off(v, v.until.saturating_sub(start) as i32);
                }
                on
            });
        }
    }
    fn strike(
        &mut self,
        event: &Event,
        start: u64,
        from: u64,
        route: Route,
        reach: f32,
        keys: &mut impl Keys,
    ) {
        let now = event.start.max(from);
        let at = (now - start) as i32;
        match &event.midi {
            Some(Signal::Midi(midi)) => return keys.midi(*midi, at),
            Some(Signal::Bend(b)) => {
                self.lane = *b;
                if route == Route::Mpe {
                    for v in &mut self.held {
                        Self::steer(*b, v, route, now, at, keys);
                    }
                } else {
                    self.turn(reach, at, keys);
                }
                return;
            }
            None => {}
        }
        self.held.retain(|v| {
            let on = v.until > now;
            if !on {
                keys.off(v, v.until.saturating_sub(start) as i32);
            }
            on
        });
        if self.held.len() == 128 {
            keys.off(&self.held.remove(0), at);
        }
        if event.velocity <= 0. {
            return;
        }
        let touch = event.touch.as_deref().copied();
        let mut voice = Voice {
            pitch: event.pitch,
            start: event.start,
            until: event.end,
            channel: 0,
            id: None,
            touch,
            told: f32::NAN,
        };
        match route {
            Route::Mpe => {
                // The channel left alone the longest has the least of its last note ringing.
                let free = |i: &usize| {
                    let busy = self.held.iter().any(|v| usize::from(v.channel) == *i);
                    (busy, self.used[*i])
                };
                let i = (1..16).min_by_key(free).unwrap();
                self.used[i] = now + 1;
                voice.channel = i as u8;
                Self::steer(self.lane, &mut voice, route, now, at, keys);
                let e = touch.map_or_else(Expression::default, |t| t.expression);
                let channel = midi_channel(voice.channel);
                keys.midi(
                    MidiEvent::ControlChange {
                        channel,
                        controller: 74,
                        value: (e.timbre * 127.).round() as u8,
                    },
                    at,
                );
                keys.midi(
                    MidiEvent::ChannelAftertouch {
                        channel,
                        pressure: (e.pressure * 127.).round() as u8,
                    },
                    at,
                );
            }
            Route::Wheel(range) => {
                let length = event.end.saturating_sub(event.start).max(1) as f32;
                let progress = (now - event.start) as f32 / length;
                self.own = touch.map_or(0., |t| t.bend(progress));
                self.turn(range, at, keys);
            }
            Route::Note { .. } => voice.told = 0.,
        }
        let velocity = (event.velocity * 127.).round().max(1.) as u8;
        let named = matches!(route, Route::Note { .. }) && touch.is_some();
        voice.id = keys.on(&voice, velocity, named, at);
        if let (Route::Note { pan, timbre }, Some(id), Some(t)) = (route, voice.id, touch) {
            Self::steer(self.lane, &mut voice, route, now, at, keys);
            let e = t.expression;
            if pan && e.pan != 0. {
                let value = f64::from(e.pan) * 0.5 + 0.5;
                keys.express(id, NoteExpressionType::Pan, value, at);
            }
            if timbre && e.timbre != Expression::default().timbre {
                keys.express(id, NoteExpressionType::Brightness, e.timbre.into(), at);
            }
        }
        if let (Some(t), false) = (touch, route == Route::Mpe)
            && t.expression.pressure > 0.
        {
            keys.midi(
                MidiEvent::PolyAftertouch {
                    channel: MidiChannel::Ch1,
                    note: voice.pitch,
                    pressure: (t.expression.pressure * 127.).round() as u8,
                },
                at,
            );
        }
        self.held.push(voice);
    }
}

pub(super) struct Rack {
    stages: Vec<Stage>,
    notes: Notes,
    bus: bool,
    block: [Frame; QUANTUM],
    cursor: usize,
    latency: usize,
    discard: usize,
    /// The first frame no plug-in has been given yet.
    next: u64,
    clock: Clock,
    meter: MeterMap,
    failure: Option<String>,
}

impl Rack {
    pub(super) fn prepare(t: &Track, p: &Project, rate: u32, clock: Clock) -> Option<Box<Self>> {
        if t.disabled || t.frozen.is_some() || !t.inserts.iter().any(|s| !s.bypass) {
            return None;
        }
        let mut stages = Vec::new();
        let mut failure = None;
        let mut latency = 0;
        for (i, slot) in t
            .inserts
            .iter()
            .enumerate()
            .filter(|(_, slot)| !slot.bypass)
        {
            let stage = Stage::new(slot, i, rate, p.bpm);
            slot.mark_failed(stage.is_err());
            match stage {
                Ok(stage) => {
                    let samples = stage.plugin.latency_samples() as usize;
                    if samples > rate as usize / 2 || latency + samples > rate as usize {
                        slot.mark_failed(true);
                        failure =
                            Some(format!("{} reports too much processing latency", slot.name));
                    } else {
                        latency += samples;
                        stages.push(stage);
                    }
                }
                Err(e) => failure = Some(format!("Cannot load {} · {e}", slot.name)),
            }
        }
        Some(Box::new(Self {
            stages,
            notes: Notes {
                held: Vec::with_capacity(128),
                chase: true,
                ..Default::default()
            },
            bus: t.bus,
            block: [[0.; 2]; QUANTUM],
            cursor: if t.bus { 0 } else { QUANTUM },
            latency,
            discard: latency,
            next: 0,
            clock,
            meter: p.meter.clone(),
            failure,
        }))
    }
    pub(super) fn reset(&mut self) {
        self.cursor = if self.bus {
            self.block.fill([0.; 2]);
            0
        } else {
            QUANTUM
        };
        self.notes.chase = true;
        self.discard = self.latency;
        self.next = 0;
    }
    /// Has plug-ins drop their tails. Stopping and starting is how a host asks for that.
    pub(super) fn flush(&mut self) {
        self.notes.hush = true;
        for stage in &mut self.stages {
            if stage.plugin.stop_processing().is_err() || stage.plugin.start_processing().is_err() {
                stage.slot.mark_failed(true);
            }
        }
    }
    pub(super) fn next(&self) -> u64 {
        self.next
    }

    fn fill(&mut self, channel: &mut Channel, start: u64, rate: f64) {
        self.next = start + QUANTUM as u64;
        let position = TransportPosition {
            samples: start as i64,
            quarter_notes: self.clock.beat(start as f64 / rate),
        };
        let sig = self.meter.signature_at(position.quarter_notes as f32);
        if self.bus {
            // A bus cannot look ahead. Its block already holds the preceding quantum of routed input.
            self.discard = 0;
        } else if self.stages.first().is_some_and(|s| s.slot.instrument) {
            self.block.fill([0.; 2]);
        } else {
            for (i, out) in self.block.iter_mut().enumerate() {
                *out = channel.source(start + i as u64, rate);
            }
        }
        for stage in &mut self.stages {
            // The plug-in checks every value itself. One it refuses leaves the last in place.
            let plugin = &mut stage.plugin;
            _ = plugin.set_tempo(self.clock.bpm_at(position.quarter_notes));
            for (id, value) in stage.edits.drain(..) {
                _ = plugin.set_parameter_at(id, value, 0);
            }
            if let Some(m) = &channel.motion {
                for lane in m.lanes.active() {
                    if let AutomationTarget::Plugin(slot, id) = lane.target
                        && slot.0 == stage.slot.id.0
                    {
                        let value = lane.at(position.quarter_notes as f32);
                        _ = plugin.set_parameter_at(id, value.into(), 0);
                    }
                }
            }
            _ = plugin.set_transport_position(position);
            _ = plugin.set_time_signature(sig.numerator.into(), sig.denominator.into());
            let audio = &mut stage.buffers;
            if stage.slot.instrument {
                self.notes.send(&channel.events, start, stage.route, plugin);
            } else {
                for (index, x) in self.block.iter().enumerate() {
                    audio.inputs[0][index] = x[0];
                    audio.inputs[1][index] = x[1];
                }
            }
            for out in &mut audio.outputs {
                out.fill(0.);
            }
            if plugin.process_audio(audio).is_err()
                || audio.outputs.iter().flatten().any(|x| !x.is_finite())
            {
                stage.slot.mark_failed(true);
                self.block.fill([0.; 2]);
                self.failure.get_or_insert_with(String::new);
                break;
            }
            for (i, x) in self.block.iter_mut().enumerate() {
                *x = [
                    audio.outputs[0][i].clamp(-16., 16.),
                    audio.outputs[1][i].clamp(-16., 16.),
                ];
            }
        }
        self.cursor = self.discard.min(QUANTUM);
        self.discard -= self.cursor;
    }
}

// Replacing a rack hands the retired instance back to the compiler for
// destruction. A fader drag or parameter tweak never reloads a plug-in.
pub(super) enum Update {
    Keep,
    Replace(Option<Box<Rack>>),
    Parameters {
        edits: Vec<(usize, u32, f64)>,
        clock: Option<(MeterMap, Clock)>,
    },
}
impl Update {
    pub(super) fn prepare(
        old: &Track,
        new: &Track,
        p: &Project,
        rate: u32,
        clock: Clock,
        clock_changed: bool,
    ) -> Self {
        if old.disabled != new.disabled || old.frozen != new.frozen {
            return Self::Replace(Rack::prepare(new, p, rate, clock));
        }
        if !clock_changed && old.inserts == new.inserts && old.automation == new.automation {
            return Self::Keep;
        }
        let replace = || Self::Replace(Rack::prepare(new, p, rate, clock.clone()));
        if old.inserts.len() != new.inserts.len() {
            return replace();
        }
        let mut edits = Vec::new();
        for (i, (a, b)) in old.inserts.iter().zip(&new.inserts).enumerate() {
            if a.uid != b.uid
                || a.bypass != b.bypass
                || a.instrument != b.instrument
                || a.preset != b.preset
                || a.bends != b.bends
                || a.failed()
            {
                return replace();
            }
            // Removing or bypassing a lane must restore the saved knob value.
            for lane in old.automation.active() {
                if let AutomationTarget::Plugin(slot, id) = lane.target
                    && slot.0 == b.id.0
                    && !new.automation.active().any(|l| l.target == lane.target)
                {
                    let Some(value) = b.shown(id) else {
                        return replace();
                    };
                    edits.push((i, id, value));
                }
            }
            if a.settings == b.settings || b.bypass {
                continue;
            }
            for &(id, value) in &b.settings {
                if a.value(id) != Some(value) {
                    edits.push((i, id, value));
                }
            }
            for &(id, _) in &a.settings {
                if b.value(id).is_none() {
                    let Some(initial) = b.shown(id) else {
                        return replace();
                    };
                    edits.push((i, id, initial));
                }
            }
        }
        if edits.len() > 256 {
            return replace();
        }
        Self::Parameters {
            edits,
            clock: clock_changed.then(|| (p.meter.clone(), clock)),
        }
    }
    pub(super) fn install(&mut self, ch: &mut Channel, position: u64) {
        match self {
            Self::Keep => (),
            Self::Replace(new) => {
                std::mem::swap(&mut ch.rack, new);
                ch.seek_events(position, false);
            }
            Self::Parameters { edits, clock } => {
                if let Some(rack) = &mut ch.rack {
                    if let Some((meter, clock)) = clock {
                        std::mem::swap(&mut rack.meter, meter);
                        std::mem::swap(&mut rack.clock, clock);
                    }
                    for &(index, id, value) in edits.iter() {
                        if let Some(stage) = rack.stages.iter_mut().find(|s| s.index == index) {
                            stage.edit(id, value);
                        }
                    }
                }
            }
        }
    }
}
impl Channel {
    pub(super) fn plugin_frame(&mut self, f: u64, sr: f64, input: Frame) -> Frame {
        let rack = self.rack.as_mut().unwrap();
        if rack.failure.is_some() {
            return [0.; 2];
        }
        if rack.cursor == QUANTUM {
            let mut rack = self.rack.take().unwrap();
            while rack.cursor == QUANTUM {
                let start = if rack.bus {
                    f.saturating_sub(QUANTUM as u64)
                } else {
                    f + (rack.latency - rack.discard) as u64
                };
                rack.fill(self, start, sr);
            }
            self.rack = Some(rack);
        }
        let rack = self.rack.as_mut().unwrap();
        let result = rack.block[rack.cursor];
        if rack.bus {
            rack.block[rack.cursor] = input;
        }
        rack.cursor += 1;
        result
    }
}
impl Renderer {
    pub(super) fn check_plugins(&self) -> Result<()> {
        for (_, ch) in &self.tracks {
            if let Some(e) = ch.rack.as_ref().and_then(|r| r.failure.as_deref()) {
                bail!(
                    "{} · Check or bypass the insert in Mixer → VST 3",
                    if e.is_empty() {
                        "VST 3 processing failed"
                    } else {
                        e
                    }
                )
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unapproved_plugin_cannot_execute_or_export_a_wrong_mix() {
        let mut p = Project::demo();
        p.tracks[0].inserts.push(
            serde_json::from_value(serde_json::json!({
                "uid":"0123456789abcdef0123456789abcdef", "name":"Not installed",
                "instrument":false, "bypass":false, "settings":[]
            }))
            .unwrap(),
        );
        let mut out = Cursor::new(Vec::new());
        assert!(wav(&mut out, &p, 48000, 0., 1024, false).is_err());
        assert!(out.get_ref().is_empty());
        p.tracks[0].inserts[0].bypass = true;
        wav(&mut out, &p, 48000, 0., 1024, false).unwrap();
        assert_eq!(&out.get_ref()[..4], b"RIFF");
    }

    #[test]
    // VIBE_TEST_GATE is a zero-latency stereo VST3 instrument fixture.
    // It emits 0.5 while a MIDI note is held and zero otherwise.
    #[ignore = "requires a VST 3 gate instrument fixture"]
    fn gate_fixture() -> Result<()> {
        let path = std::path::PathBuf::from(
            std::env::var_os("VIBE_TEST_GATE").context("Set VIBE_TEST_GATE")?,
        );
        let gate = plugins::inspect(&path)?.remove(0);
        assert!(gate.instrument);
        let slot = gate.slot();
        plugins::authorize(gate)?;
        let mut p = Project {
            bpm: 120.,
            ..Project::default()
        };
        let mut track = Track::new("Gate", Sound::Keys);
        let mut clip = Clip::new("Gate", 0., 4.);
        clip.add(60, 0.01, 0.02, 0.9);
        clip.add(62, 0.05, 0.01, 0.75);
        track.clips.push(clip);
        track.inserts.push(slot);
        p.tracks.push(track);
        p.validate()?;
        let mut engine = Renderer::new(&p, 48000, false);
        engine.check_plugins()?;
        for n in 0..1600 {
            let x = engine.next().unwrap()[0];
            let open = (240..720).contains(&n) || (1200..1440).contains(&n);
            assert_eq!(x.abs() > 0.1, open, "sample {n} = {x}");
        }
        engine.seek(0.015);
        assert!(engine.next().unwrap()[0] > 0.1, "MIDI note chase");
        engine.seek(0.04);
        assert!(
            engine.next().unwrap()[0].abs() < 0.001,
            "stuck notes after seek"
        );
        Ok(())
    }
    #[derive(Default)]
    struct Heard {
        now: u64,
        next: i32,
        on: Vec<(u64, u8, MidiChannel)>,
        off: Vec<(u64, u8)>,
        wheel: Vec<(u64, MidiChannel, u16)>,
        tuning: Vec<(u64, f64)>,
    }
    impl Keys for Heard {
        fn on(&mut self, v: &Voice, _: u8, named: bool, at: i32) -> Option<NoteId> {
            let at = self.now + at as u64;
            self.on.push((at, v.pitch, midi_channel(v.channel)));
            self.next += 1;
            named.then(|| NoteId::from_raw(self.next))
        }
        fn off(&mut self, v: &Voice, at: i32) {
            self.off.push((self.now + at as u64, v.pitch));
        }
        fn midi(&mut self, event: MidiEvent, at: i32) {
            if let MidiEvent::PitchBend { channel, value } = event {
                self.wheel.push((self.now + at as u64, channel, value));
            }
        }
        fn express(&mut self, _: NoteId, kind: NoteExpressionType, value: f64, at: i32) {
            if kind == NoteExpressionType::Tuning {
                self.tuning.push((self.now + at as u64, value));
            }
        }
    }
    /// A low C, then a slide up to the G above it, then a plain note.
    fn slide_song() -> Project {
        let mut p = Project {
            bpm: 120.,
            ..Default::default()
        };
        let mut c = Clip::new("Slide", 0., 8.);
        c.add(36, 0., 2., 0.8);
        c.add(43, 2., 4., 0.8);
        c.add(48, 6., 1., 0.8);
        c.notes[1].expression.articulation = Articulation::Slide;
        c.notes[1].expression.glide = 0.5;
        let mut t = Track::new("Sub", Sound::Bass);
        t.clips.push(c);
        p.tracks.push(t);
        p
    }
    fn play(p: &Project, route: Route, from: u64) -> Heard {
        let mut p = p.clone();
        let slot = serde_json::from_value(serde_json::json!({
            "uid":"0123456789abcdef0123456789abcdef", "name":"Synth",
            "instrument":true, "bypass":false, "settings":[]
        }));
        p.tracks[0].inserts.push(slot.unwrap());
        let events = Channel::score(&p.tracks[0], &p, 48000, p.clock(), None);
        let mut notes = Notes {
            chase: true,
            ..Default::default()
        };
        let mut heard = Heard::default();
        for block in 0..1600 {
            heard.now = from + block * QUANTUM as u64;
            notes.send(&events, heard.now, route, &mut heard);
        }
        heard
    }

    #[test]
    fn slides_reach_a_plugin_by_note_wheel_or_channel() {
        let p = slide_song();
        let note = Route::Note {
            pan: false,
            timbre: false,
        };
        let h = play(&p, note, 0);
        assert_eq!(
            h.on.iter().map(|n| n.0).collect::<Vec<_>>(),
            [0, 48000, 144000]
        );
        assert_eq!(
            h.off.iter().map(|n| n.0).collect::<Vec<_>>(),
            [48000, 144000, 168000]
        );
        // Seven semitones below the G, up to it halfway through the note.
        let semis = |v: f64| (v - 0.5) * 240.;
        assert_eq!(h.tuning[0].0, 48000);
        assert!((semis(h.tuning[0].1) + 7.).abs() < 1e-3);
        let middle = h.tuning.iter().find(|t| t.0 == 72000).unwrap();
        assert!((semis(middle.1) + 3.5).abs() < 0.01);
        assert!(semis(h.tuning.last().unwrap().1).abs() < 1e-3);
        assert!(h.tuning.windows(2).all(|w| w[0].1 < w[1].1));

        let h = play(&p, Route::Wheel(12.), 0);
        let semis = |v: u16| (f32::from(v) - 8192.) / 8191. * 12.;
        let start = h.wheel.iter().find(|w| w.0 == 48000).unwrap();
        assert!((semis(start.2) + 7.).abs() < 0.01);
        assert_eq!(h.wheel.last().unwrap().2, 8192);
        // A wheel that reaches less goes as far as it can.
        let h = play(&p, Route::Wheel(2.), 0);
        assert!(h.wheel.iter().any(|w| w.2 == 1) && h.wheel.last().unwrap().2 == 8192);

        let h = play(&p, Route::Mpe, 0);
        assert!(h.on.windows(2).all(|n| n[0].2 != n[1].2));
        assert!(h.on.iter().all(|n| n.2 != MidiChannel::Ch1));
        let bent: Vec<_> = h.wheel.iter().filter(|w| w.2 != 8192).collect();
        assert!(!bent.is_empty() && bent.iter().all(|w| w.1 == h.on[1].2));
    }

    #[test]
    fn a_seek_into_a_slide_finds_its_pitch() {
        let mut p = slide_song();
        let h = play(&p, Route::Wheel(12.), 72000);
        assert_eq!(h.on[0], (72000, 43, MidiChannel::Ch1));
        let there = h.wheel.iter().rfind(|w| w.0 == 72000).unwrap();
        let semis = (f32::from(there.2) - 8192.) / 8191. * 12.;
        assert!((semis + 3.5).abs() < 0.01, "{semis}");
        // The pitch lane holds across a seek, and moves smoothly between its points.
        let c = &mut p.tracks[0].clips[0];
        c.notes.truncate(1);
        c.notes[0].duration = 8.;
        for (beat, value) in [(0., 0.), (4., 2.)] {
            c.controls.push(ControlPoint {
                control: crate::model::Control::PitchBend,
                beat,
                value,
                glide: true,
            });
        }
        let h = play(&p, Route::Wheel(2.), 0);
        assert!(h.wheel.len() > 300);
        assert!(h.wheel.windows(2).all(|w| w[1].2 - w[0].2 < 32));
        let h = play(&p, Route::Wheel(2.), 120000);
        assert_eq!(h.wheel[0].2, 16383);
    }

    fn hertz(x: &[f32], rate: f32) -> f32 {
        // The lag whose copy matches best, among those a bass can have.
        let score = |lag: usize| -> f32 {
            let n = x.len() - 1600;
            let (a, b) = (&x[..n], &x[lag..lag + n]);
            let dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
            let power = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
            dot / (power(a) * power(b)).sqrt().max(1e-9)
        };
        let all: Vec<_> = (150..1600).map(score).collect();
        let top = all.iter().copied().fold(0., f32::max);
        let i = (1..all.len() - 1)
            .find(|&i| all[i] > top * 0.97 && all[i] >= all[i - 1] && all[i] >= all[i + 1])
            .unwrap_or(0);
        rate / (150 + i) as f32
    }
    /// Point VIBE_TEST_SYNTH at an instrument whose first sound has a clear pitch.
    #[test]
    #[ignore = "requires a VST 3 synth"]
    fn real_synth_slides_and_loads_its_own_sounds() -> Result<()> {
        let path = std::env::var_os("VIBE_TEST_SYNTH").context("Set VIBE_TEST_SYNTH")?;
        let found = plugins::inspect(Path::new(&path))?;
        let entry = found.into_iter().find(|e| e.instrument).unwrap();
        plugins::authorize(entry.clone())?;
        let programs = entry.programs.clone().unwrap_or_default();
        println!("{} · {} programs", entry.name, programs.len());
        let slot = entry.slot();
        let plugin = plugins::open(&slot, 48000)?;
        println!("{:?}", Route::of(&slot, &plugin));
        drop(plugin);
        let mut p = slide_song();
        p.tracks[0].space = 0.;
        p.tracks[0].inserts.push(slot);
        for bends in [Bends::Auto, Bends::Wheel(2), Bends::Wheel(12), Bends::Mpe] {
            p.tracks[0].inserts[0].bends = bends;
            let mut engine = Renderer::new(&p, 48000, false);
            engine.check_plugins()?;
            let x: Vec<f32> = (0..160000).map(|_| engine.next().unwrap()[0]).collect();
            let at = |f: usize| hertz(&x[f..f + 4800], 48000.);
            let heard = [20000, 48500, 60000, 72000, 84000, 120000].map(at);
            println!("{bends:?} {heard:.1?}");
        }
        // A jump to a silent place is silent at once.
        let mut far = p.clone();
        far.tracks[0].inserts[0].bends = Bends::Auto;
        far.tracks[0].clips[0].length = 40.;
        let mut engine = Renderer::new(&far, 48000, false);
        engine.check_plugins()?;
        (0..40000).for_each(|_| _ = engine.next());
        let start = std::time::Instant::now();
        engine.seek(30.);
        // A synth may fade what it cuts, to avoid a click.
        (0..960).for_each(|_| _ = engine.next());
        println!("jump took {:?}", start.elapsed());
        let left = (0..9600).fold(0f32, |m, _| m.max(engine.next().unwrap()[0].abs()));
        assert!(left < 1e-3, "{left} left after a jump");
        engine.seek(0.);
        let back = (0..9600).fold(0f32, |m, _| m.max(engine.next().unwrap()[0].abs()));
        assert!(back > 0.01, "silent after a jump");
        for one in programs.iter().take(4) {
            let source = plugins::Source::Program(one.unit, one.index);
            let preset = plugins::load_preset(&entry.uid, &one.name, &source)?;
            p.tracks[0].inserts[0].start_from(Some(preset.clone()));
            p.validate()?;
            let mut engine = Renderer::new(&p, 48000, false);
            engine.check_plugins()?;
            let power: f32 = (0..48000).map(|_| engine.next().unwrap()[0].powi(2)).sum();
            println!("{} {} {power}", preset.name, &preset.state[..8]);
        }
        Ok(())
    }
    /// Point VIBE_TEST_GAIN at the VST3 crate's Gain example (built as a cdylib).
    #[test]
    #[ignore = "requires the external Gain.vst3 example"]
    fn real_vst3_gain_on_live_edits_and_export() -> Result<()> {
        let path = std::env::var_os("VIBE_TEST_GAIN").context("Set VIBE_TEST_GAIN")?;
        let gain = plugins::inspect(Path::new(&path))?.remove(0);
        assert!(!gain.instrument);
        let param = gain.controls[0].id;
        let mut slot = gain.slot();
        plugins::authorize(gain)?;
        slot.set(param, 0.5);
        let mut p = Project::demo();
        p.tracks.truncate(1);
        p.tracks[0].space = 0.;
        let mut dry = Renderer::new(&p, 48000, true);
        p.tracks[0].inserts.push(slot);
        let mut wet = Renderer::new(&p, 48000, true);
        wet.check_plugins()?;
        let mut peak = 0f32;
        for i in 0..10000 {
            if i == 4096 {
                let before = p.clone();
                p.tracks[0].inserts[0].set(param, 0.25);
                wet.refresh(&before, &p);
            }
            let x = dry.next().unwrap()[0];
            let y = wet.next().unwrap()[0];
            peak = peak.max(y.abs());
            if !(4096..=4500).contains(&i) {
                assert!(
                    (x * (if i < 4096 { 0.5 } else { 0.25 }) - y).abs() < 1e-4,
                    "frame {i} in {x} out {y}"
                );
            }
        }
        assert!(peak > 0.001);
        wet.check_plugins()?;
        let saved = serde_json::to_vec(&p)?;
        let copy: Project = serde_json::from_slice(&saved)?;
        assert_eq!(copy, p);
        let mut out = Cursor::new(Vec::new());
        wav(&mut out, &copy, 48000, 0., 12000, false)?;
        let samples = hound::WavReader::new(Cursor::new(out.into_inner()))?
            .into_samples::<i16>()
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(samples.len(), 24000);
        assert!(samples.iter().any(|x| x.unsigned_abs() > 30));
        Ok(())
    }
}
