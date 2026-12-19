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
impl Channel {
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
        vel as f32 / 127.,
    )
}
pub fn import(p: &mut Project, bytes: &[u8]) -> Result<()> {
    let smf = Smf::parse(bytes)?;
    let Timing::Metrical(ppq) = smf.header.timing else {
        bail!("Use a beat-based MIDI file")
    };
    let ppq = ppq.as_int() as f32;
    ensure!(
        smf.header.format != Format::Sequential && ppq > 0.,
        "Use format 0 or 1 MIDI with PPQ timing"
    );
    let mut tempo = None;
    let empty = p.tracks.is_empty();
    let old = p.tracks.len();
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
                    let ch = channels.entry(channel.as_int()).or_default();
                    match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() != 0 => ch
                            .held
                            .entry(key.as_int())
                            .or_default()
                            .push_back((tick, vel.as_int())),
                        MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. } => {
                            ch.release(key.as_int(), tick, ppq)
                        }
                        MidiMessage::Controller { controller, value }
                            if controller.as_int() == 64 =>
                        {
                            if value.as_int() >= 64 {
                                ch.pedal = true
                            } else {
                                ch.lift(tick, ppq)
                            }
                        }
                        MidiMessage::ProgramChange { program } => ch.program = program.as_int(),
                        _ => {}
                    }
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
            let mut clip = Clip::new(&track.name, 0., (end / 4.).ceil() * 4.);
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
    p.validate()
}
pub fn export(p: &Project, path: &Path) -> Result<()> {
    const PPQ: u16 = 480;
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(PPQ.into())));
    let meta = |m| TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(m),
    };
    smf.tracks.push(vec![
        meta(MetaMessage::Tempo(u24::new(
            (60_000_000. / p.bpm).round() as u32
        ))),
        meta(MetaMessage::TimeSignature(4, 2, 24, 8)),
        meta(MetaMessage::EndOfTrack),
    ]);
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
                        vel: ((n.velocity * 127.).round().max(1.) as u8).into(),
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
