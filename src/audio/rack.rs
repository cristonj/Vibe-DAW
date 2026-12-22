//! Plug-ins live in the same channel on playback, audition and export. Build
//! instances and edit lists on the score compiler. The device callback never
//! calls plug-in code. A block is computed ahead only for tracks with inserts.
use super::*;
use crate::plugins::{self, QUANTUM, Slot};
use vst3_host::{
    AudioBuffers, MidiChannel, MidiEvent, RealtimePluginRunner, RtControl, TransportPosition,
};

pub(super) fn controls(events: &mut Vec<Event>, c: &Clip, frame: &impl Fn(f32) -> u64) {
    use crate::model::Control::*;
    for p in &c.controls {
        let channel = MidiChannel::Ch1;
        let value = (p.value * 127.).round() as u8;
        let midi = match p.control {
            PitchBend => MidiEvent::PitchBend {
                channel,
                value: (8192. + 8192. * p.value / 48.).clamp(0., 16383.) as u16,
            },
            Pressure => MidiEvent::ChannelAftertouch {
                channel,
                pressure: value,
            },
            kind => MidiEvent::ControlChange {
                channel,
                controller: match kind {
                    Modulation => 1,
                    Expression => 11,
                    Sustain => 64,
                    Cc(n) => n,
                    _ => unreachable!(),
                },
                value,
            },
        };
        let beat = c.start + p.beat;
        let start = frame(beat);
        events.push(Event {
            start,
            end: start + 1,
            beat,
            midi: Some(midi),
            performance: None,
            velocity: 0.,
            pitch: 0,
            hz: 0.,
            through: 0,
            recording: None,
        });
    }
}
struct Stage {
    runner: Option<RealtimePluginRunner>,
    control: RtControl,
    buffers: AudioBuffers,
    slot: Slot,
    index: usize,
}
impl Stage {
    fn new(slot: &Slot, index: usize, rate: u32, bpm: f32) -> Result<Self> {
        let mut plugin = plugins::open(slot, rate)?;
        plugin.set_tempo(bpm as f64)?;
        plugin.set_playing(true)?;
        let (mut runner, control) = RealtimePluginRunner::new(plugin, 1024);
        runner.start()?;
        Ok(Self {
            runner: Some(runner),
            control,
            slot: slot.clone(),
            index,
            buffers: AudioBuffers::new(
                if slot.instrument { 0 } else { 2 },
                2,
                QUANTUM,
                rate as f64,
            ),
        })
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(mut runner) = self.runner.take() {
            let _ = runner.stop();
            drop(runner.into_plugin());
        }
    }
}

#[derive(Default)]
struct Notes {
    held: Vec<(u8, u64)>,
    chase: bool,
}

impl Notes {
    // Emit note-offs before an attack at the same sample, even when a note
    // spans blocks. A seek also picks up sustains starting before the cursor.
    fn send(&mut self, events: &[Event], start: u64, control: &mut RtControl) {
        let end = start + QUANTUM as u64;
        let first = if self.chase {
            events.partition_point(|e| e.through <= start)
        } else {
            events.partition_point(|e| e.start < start)
        };
        let off = |control: &mut RtControl, note, at| {
            control.send_midi_at(
                MidiEvent::NoteOff {
                    channel: MidiChannel::Ch1,
                    note,
                    velocity: 0,
                },
                at,
            );
        };
        if self.chase {
            for (pitch, _) in self.held.drain(..) {
                off(control, pitch, 0);
            }
            self.chase = false;
        }
        for event in events[first..]
            .iter()
            .take_while(|e| e.start < end)
            .filter(|e| e.end > start)
        {
            let at = event.start.max(start);
            if let Some(midi) = &event.midi {
                control.send_midi_at(*midi, (at - start) as i32);
                continue;
            }
            self.held.retain(|&(pitch, until)| {
                if until <= at {
                    off(control, pitch, until.saturating_sub(start) as i32);
                    false
                } else {
                    true
                }
            });
            if self.held.len() == 128 {
                off(control, self.held.swap_remove(0).0, (at - start) as i32);
            }
            if event.velocity > 0. {
                control.send_midi_at(
                    MidiEvent::NoteOn {
                        channel: MidiChannel::Ch1,
                        note: event.pitch,
                        velocity: (event.velocity * 127.).round().max(1.) as u8,
                    },
                    (at - start) as i32,
                );
                self.held.push((event.pitch, event.end));
            }
        }
        self.held.retain(|&(note, until)| {
            if until < end {
                off(control, note, until.saturating_sub(start) as i32);
                false
            } else {
                true
            }
        });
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
                    let samples =
                        stage.runner.as_ref().unwrap().plugin().latency_samples() as usize;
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
            let control = &mut stage.control;
            if !self.clock.constant() {
                control.set_tempo(self.clock.bpm_at(position.quarter_notes));
            }
            if let Some(m) = &channel.motion {
                for lane in m.lanes.active() {
                    if let AutomationTarget::Plugin(slot, id) = lane.target
                        && slot.0 == stage.slot.id.0
                    {
                        control.set_parameter(id, lane.at(position.quarter_notes as f32) as f64);
                    }
                }
            }
            control.set_transport_position(position);
            control.set_time_signature(sig.numerator.into(), sig.denominator.into());
            let audio = &mut stage.buffers;
            if stage.slot.instrument {
                self.notes.send(&channel.events, start, control);
            } else {
                for (index, x) in self.block.iter().enumerate() {
                    audio.inputs[0][index] = x[0];
                    audio.inputs[1][index] = x[1];
                }
            }
            for out in &mut audio.outputs {
                out.fill(0.);
            }
            if control.dropped_command_count() != 0
                || stage.runner.as_mut().unwrap().process(audio).is_err()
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
        clock: Option<(MeterMap, Clock, f64)>,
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
            if a.uid != b.uid || a.bypass != b.bypass || a.instrument != b.instrument || a.failed()
            {
                return replace();
            }
            // Removing or bypassing a lane must restore the saved knob value.
            for lane in old.automation.active() {
                if let AutomationTarget::Plugin(slot, id) = lane.target
                    && slot.0 == b.id.0
                    && !new.automation.active().any(|l| l.target == lane.target)
                {
                    let Some(value) = b.value(id).or_else(|| {
                        plugins::lookup(&b.uid)
                            .and_then(|e| e.controls.iter().find(|p| p.id == id).map(|p| p.initial))
                    }) else {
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
                    let Some(initial) = plugins::lookup(&a.uid)
                        .and_then(|e| e.controls.iter().find(|p| p.id == id).map(|p| p.initial))
                    else {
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
            clock: clock_changed.then(|| (p.meter.clone(), clock, p.bpm as f64)),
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
                    if let Some((meter, clock, bpm)) = clock {
                        std::mem::swap(&mut rack.meter, meter);
                        std::mem::swap(&mut rack.clock, clock);
                        for stage in &mut rack.stages {
                            stage.control.set_tempo(*bpm);
                        }
                    }
                    for &(index, id, value) in edits.iter() {
                        if let Some(stage) = rack.stages.iter_mut().find(|s| s.index == index) {
                            stage.control.set_parameter(id, value);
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
