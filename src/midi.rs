//! Import and export beat-based MIDI files using the project meter map.

use crate::{files, model::*};
use anyhow::{Result, bail, ensure};
use midly::{
    Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind, num::*,
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
};

#[derive(Default)]
struct Channel {
    held: BTreeMap<u8, VecDeque<(u64, u8)>>,
    sustained: Vec<(u8, u64, u8)>,
    pedal: bool,
    notes: Vec<Note>,
    program: u8,
}
const SUSTAIN_PEDAL: u8 = 64;
const MAX_VELOCITY: f32 = 127.;

impl Channel {
    fn handle(&mut self, message: MidiMessage, tick: u64, ppq: f32) {
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() != 0 => self
                .held
                .entry(key.as_int())
                .or_default()
                .push_back((tick, vel.as_int())),
            MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. } => {
                self.release(key.as_int(), tick, ppq)
            }
            MidiMessage::Controller { controller, value }
                if controller.as_int() == SUSTAIN_PEDAL =>
            {
                if value.as_int() >= 64 {
                    self.pedal = true
                } else {
                    self.lift(tick, ppq)
                }
            }
            MidiMessage::ProgramChange { program } => self.program = program.as_int(),
            _ => {}
        }
    }

    fn release(&mut self, pitch: u8, tick: u64, ppq: f32) {
        if let Some((start, vel)) = self.held.entry(pitch).or_default().pop_front() {
            if self.pedal {
                self.sustained.push((pitch, start, vel))
            } else {
                self.notes.push(note(pitch, start, vel, tick, ppq))
            }
        }
    }
    fn lift(&mut self, tick: u64, ppq: f32) {
        self.pedal = false;
        for (pitch, start, vel) in self.sustained.drain(..) {
            self.notes.push(note(pitch, start, vel, tick, ppq))
        }
    }
}
fn note(pitch: u8, start: u64, vel: u8, end: u64, ppq: f32) -> Note {
    Note::new(
        pitch,
        start as f32 / ppq,
        ((end - start) as f32 / ppq).max(0.01),
        vel as f32 / MAX_VELOCITY,
    )
}
fn import_meter(smf: &Smf<'_>, ppq: f32) -> Result<Option<MeterMap>> {
    let mut changes = BTreeMap::new();
    for track in &smf.tracks {
        let mut tick = 0u64;
        for event in track {
            tick += u64::from(event.delta.as_int());
            if let TrackEventKind::Meta(MetaMessage::TimeSignature(n, power, _, _)) = event.kind {
                ensure!(
                    power <= 4,
                    "MIDI time signatures require denominators up to 16"
                );
                let signature = Signature::new(n, 1 << power);
                ensure!(
                    changes
                        .insert(tick, signature)
                        .is_none_or(|old| old == signature),
                    "Conflicting MIDI time signatures at the same tick"
                );
            }
        }
    }
    if changes.is_empty() {
        return Ok(None);
    }
    // A legal boundary is an exact multiple of one sixteenth. Check ticks
    // before converting to f32 so a very late off-grid event cannot round in.
    let mut starts = Vec::with_capacity(changes.len());
    for (tick, signature) in changes {
        ensure!(
            (tick * 4).is_multiple_of(ppq as u64),
            "MIDI time signature falls inside a bar"
        );
        starts.push(((tick * 4 / ppq as u64) as f32 * 0.25, signature));
    }
    Ok(Some(MeterMap::from_starts(starts)?))
}

/// Append tracks atomically, adopting the MIDI meter only for an empty project.
pub fn import(project: &mut Project, bytes: &[u8]) -> Result<()> {
    let smf = Smf::parse(bytes)?;
    let Timing::Metrical(ppq) = smf.header.timing else {
        bail!("Use a beat-based MIDI file")
    };
    let ppq = ppq.as_int() as f32;
    ensure!(
        smf.header.format != Format::Sequential && ppq > 0.,
        "Use format 0 or 1 MIDI with PPQ timing"
    );
    let mut p = project.clone();
    let mut tempo = None;
    let empty = p.tracks.is_empty();
    let old = p.tracks.len();
    if empty && let Some(meter) = import_meter(&smf, ppq)? {
        p.meter = meter;
    }
    for events in smf.tracks {
        let mut name = String::new();
        let mut channels = BTreeMap::<u8, Channel>::new();
        let mut tick = 0u64;
        for event in events {
            tick += event.delta.as_int() as u64;
            match event.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(t))
                    if tempo.is_none() && t.as_int() > 0 =>
                {
                    tempo = Some(60_000_000. / t.as_int() as f32)
                }
                TrackEventKind::Meta(MetaMessage::TrackName(n)) => {
                    name = String::from_utf8_lossy(n).chars().take(60).collect()
                }
                TrackEventKind::Midi { channel, message } => {
                    channels
                        .entry(channel.as_int())
                        .or_default()
                        .handle(message, tick, ppq);
                }
                _ => {}
            }
        }
        for (id, mut ch) in channels {
            ch.lift(tick, ppq);
            for (key, starts) in ch.held {
                for (start, vel) in starts {
                    ch.notes.push(note(key, start, vel, tick, ppq))
                }
            }
            if ch.notes.is_empty() {
                continue;
            }
            let sound = if id == 9 {
                Sound::Drums
            } else {
                match ch.program {
                    8..=15 => Sound::Bell,
                    24..=31 => Sound::Pluck,
                    32..=39 => Sound::Bass,
                    40..=55 | 88..=95 => Sound::Pad,
                    80..=87 => Sound::Lead,
                    _ => Sound::Keys,
                }
            };
            let mut track = Track::new(if name.is_empty() { sound.name() } else { &name }, sound);
            let end = ch
                .notes
                .iter()
                .map(|n| n.start + n.duration)
                .fold(0., f32::max);
            ensure!(
                end <= MAX_BEATS,
                "MIDI notes extend beyond the end of the timeline"
            );
            let mut clip = Clip::new(&track.name, 0., p.meter.bar_end(p.meter.bar_before(end)));
            clip.notes = ch.notes.into();
            track.clips.push(clip);
            p.tracks.push(track);
        }
    }
    ensure!(p.tracks.len() > old, "No MIDI notes found");
    if empty {
        p.bpm = tempo.unwrap_or(p.bpm);
        p.loop_end = p.beats()
    }
    p.validate()?;
    *project = p;
    Ok(())
}
pub fn export(p: &Project, path: &Path) -> Result<()> {
    const PPQ: u16 = 480;
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(PPQ.into())));
    let meta = |m| TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(m),
    };
    let mut conductor = vec![meta(MetaMessage::Tempo(u24::new(
        (60_000_000. / p.bpm).round() as u32,
    )))];
    let mut prev = 0;
    for marker in p.meter.changes() {
        let tick = (marker.start * PPQ as f32) as u32;
        let sig = marker.signature;
        let mut change = meta(MetaMessage::TimeSignature(
            sig.numerator,
            sig.denominator.trailing_zeros() as u8,
            96 / sig.denominator,
            8,
        ));
        change.delta = (tick - prev).into();
        conductor.push(change);
        prev = tick;
    }
    conductor.push(meta(MetaMessage::EndOfTrack));
    smf.tracks.push(conductor);
    let mut channels = (0..16).filter(|n| *n != 9).cycle();
    for t in &p.tracks {
        if t.sound == Sound::Audio {
            continue;
        }
        let channel = u4::new(if t.sound == Sound::Drums {
            9
        } else {
            channels.next().unwrap()
        });
        let event = |message| TrackEventKind::Midi { channel, message };
        let preset = match t.sound {
            Sound::Keys => 4,
            Sound::Bass => 33,
            Sound::Pad => 89,
            Sound::Lead => 81,
            Sound::Pluck => 25,
            Sound::Bell => 10,
            _ => 0,
        };
        let mut events = vec![
            meta(MetaMessage::TrackName(t.name.as_bytes())),
            TrackEvent {
                delta: 0.into(),
                kind: event(MidiMessage::ProgramChange {
                    program: preset.into(),
                }),
            },
        ];
        let mut times = vec![];
        for c in &t.clips {
            for n in &c.notes {
                let on = ((c.start + n.start) * PPQ as f32).round() as u32;
                let off = (((c.start + n.start + n.duration).min(c.end()) * PPQ as f32).round()
                    as u32)
                    .max(on + 1);
                let key = n.pitch.into();
                times.push((
                    on,
                    1,
                    event(MidiMessage::NoteOn {
                        key,
                        vel: ((n.velocity * MAX_VELOCITY).round().max(1.) as u8).into(),
                    }),
                ));
                times.push((off, 0, event(MidiMessage::NoteOff { key, vel: 0.into() })));
            }
        }
        if times.is_empty() {
            continue;
        }
        times.sort_by_key(|e| (e.0, e.1));
        let mut prev = 0;
        for (time, _, kind) in times {
            events.push(TrackEvent {
                delta: (time - prev).into(),
                kind,
            });
            prev = time
        }
        events.push(meta(MetaMessage::EndOfTrack));
        smf.tracks.push(events)
    }
    ensure!(smf.tracks.len() > 1, "Add notes before exporting MIDI");
    files::atomic(path, |f| {
        smf.write_std(f)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_midi_round_trip_preserves_fractional_downbeats_and_local_project_grid() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("seven.mid");
        let mut source = Project::default();
        source.set_meter(1, Some(Signature::new(7, 8)))?;
        source.set_meter(2, Some(Signature::new(3, 4)))?;
        source.set_meter(3, Some(Signature::new(9, 16)))?;
        let mut track = Track::new("Keys", Sound::Keys);
        let mut clip = Clip::new("Phrase", 0., 8.75);
        clip.add(64, 7., 0.5, 0.9);
        track.clips.push(clip);
        source.tracks.push(track);
        export(&source, &path)?;
        let bytes = std::fs::read(path)?;
        let mut p = Project::default();
        import(&mut p, &bytes)?;
        assert_eq!(p.meter, source.meter);
        assert_eq!(p.loop_end, 8.75);
        assert_eq!(p.tracks[0].clips[0].length, 8.75);
        assert_eq!(p.tracks[0].clips[0].notes[0].start, 7.);

        p.meter = MeterMap::default();
        p.bpm = 126.;
        import(&mut p, &bytes)?;
        assert_eq!(p.meter, MeterMap::default());
        assert_eq!(p.bpm, 126.);
        assert_eq!(p.tracks[1].clips[0].length, 8.);
        Ok(())
    }

    #[test]
    fn meter_import_rejects_unrepresentable_midi_without_partial_edits() -> Result<()> {
        let mut smf = Smf::new(Header::new(
            Format::SingleTrack,
            Timing::Metrical(480.into()),
        ));
        for (tick, n, power) in [(960, 3, 2), (1, 3, 2), (0, 0, 2), (0, 4, 250)] {
            smf.tracks = vec![vec![TrackEvent {
                delta: tick.into(),
                kind: TrackEventKind::Meta(MetaMessage::TimeSignature(n, power, 24, 8)),
            }]];
            let mut bytes = Vec::new();
            smf.write_std(&mut bytes)?;
            let mut p = Project::default();
            let error = import(&mut p, &bytes).unwrap_err();
            assert!(error.to_string().contains("time signature"), "{error}");
            assert_eq!(p, Project::default());
        }
        Ok(())
    }
}
