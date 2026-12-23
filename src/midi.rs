//! Import and export beat-based MIDI files using the project meter map.

use crate::{files, model::*};
use anyhow::{Context, Result, bail, ensure};
use midly::{
    Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind, num::*,
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
};

#[derive(Default)]
struct Channel {
    controls: Vec<ControlPoint>,
    bend_range: Option<f32>,
    rpn: [Option<u8>; 2],
    held: BTreeMap<u8, VecDeque<Held>>,
    sustained: Vec<Held>,
    pedal: bool,
    notes: Vec<Note>,
    program: u8,
}
/// A note that has started. Pressure on its own key stays with it.
#[derive(Clone, Copy)]
struct Held {
    pitch: u8,
    start: u64,
    velocity: u8,
    pressure: f32,
}
const SUSTAIN_PEDAL: u8 = 64;
const MAX_VELOCITY: f32 = 127.;

impl Channel {
    fn handle(&mut self, message: MidiMessage, tick: u64, ppq: f32) {
        let point = match message {
            MidiMessage::Controller { controller, value } => {
                let n = controller.as_int();
                match n {
                    101 => self.rpn[0] = Some(value.as_int()),
                    100 => self.rpn[1] = Some(value.as_int()),
                    6 if self.rpn == [Some(0), Some(0)] => {
                        self.bend_range = Some(value.as_int() as f32)
                    }
                    _ => {}
                }
                Some((
                    match n {
                        1 => Control::Modulation,
                        11 => Control::Expression,
                        64 => Control::Sustain,
                        _ => Control::Cc(n),
                    },
                    value.as_int() as f32 / 127.,
                ))
            }
            MidiMessage::PitchBend { bend } => Some((
                Control::PitchBend,
                bend.as_f32() * self.bend_range.unwrap_or(2.).min(48.),
            )),
            MidiMessage::ChannelAftertouch { vel } => {
                Some((Control::Pressure, vel.as_int() as f32 / 127.))
            }
            _ => None,
        };
        if let Some((control, value)) = point {
            self.controls.push(ControlPoint {
                control,
                value,
                beat: tick as f32 / ppq,
                glide: false,
            });
        }
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() != 0 => {
                self.held.entry(key.as_int()).or_default().push_back(Held {
                    pitch: key.as_int(),
                    start: tick,
                    velocity: vel.as_int(),
                    pressure: 0.,
                })
            }
            MidiMessage::Aftertouch { key, vel } => {
                for n in self.held.entry(key.as_int()).or_default() {
                    n.pressure = n.pressure.max(vel.as_int() as f32 / 127.);
                }
            }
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
        if let Some(held) = self.held.entry(pitch).or_default().pop_front() {
            if self.pedal {
                self.sustained.push(held)
            } else {
                self.notes.push(note(held, tick, ppq))
            }
        }
    }
    fn lift(&mut self, tick: u64, ppq: f32) {
        self.pedal = false;
        for held in self.sustained.drain(..) {
            self.notes.push(note(held, tick, ppq))
        }
    }
}
fn note(held: Held, end: u64, ppq: f32) -> Note {
    let mut n = Note::new(
        held.pitch,
        held.start as f32 / ppq,
        ((end - held.start) as f32 / ppq).max(0.01),
        held.velocity as f32 / MAX_VELOCITY,
    );
    n.expression.pressure = held.pressure;
    n
}
/// What an import had to leave out or change, in the order it was found.
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub notes: Vec<String>,
}
impl Imported {
    /// Up to three changes in full, or the first and how many more there were.
    pub fn summary(&self) -> Option<String> {
        match self.notes.as_slice() {
            [] => None,
            few @ [_, ..] if few.len() <= 3 => Some(few.join(" · ")),
            many => Some(format!("{} · {} more changes", many[0], many.len() - 1)),
        }
    }
}

/// The same bar in a beat length Vibe can count, such as 3/16 for 6/32.
fn meter_signature(mut n: u8, mut power: u8) -> Option<Signature> {
    while power > 4 && n > 0 && n.is_multiple_of(2) {
        n /= 2;
        power -= 1;
    }
    (power <= 4).then(|| Signature::new(n, 1 << power))
}

fn import_meter(smf: &Smf<'_>, ppq: u64, notes: &mut Vec<String>) -> Option<MeterMap> {
    // The first event at a tick wins.
    let mut changes = BTreeMap::new();
    for track in &smf.tracks {
        let mut tick = 0u64;
        for event in track {
            tick += u64::from(event.delta.as_int());
            if let TrackEventKind::Meta(MetaMessage::TimeSignature(n, power, _, _)) = event.kind {
                changes.entry(tick).or_insert((n, power));
            }
        }
    }
    if changes.is_empty() {
        return None;
    }
    let (map, skipped) =
        MeterMap::from_starts_lossy(changes.into_iter().map(|(tick, (n, power))| {
            // A legal boundary is an exact multiple of one sixteenth. Check ticks
            // before converting to f32 so a late off-grid event cannot round in.
            let whole = (tick * 4).is_multiple_of(ppq);
            let sig = meter_signature(n, power).filter(|_| whole);
            let label = match 1_u32.checked_shl(power.into()) {
                Some(beat) => format!("{n}/{beat}"),
                None => "Unreadable time signature".into(),
            };
            (tick as f32 / ppq as f32, sig, label)
        }));
    notes.extend(
        skipped
            .into_iter()
            .map(|(bar, label)| format!("{label} at bar {bar} was skipped")),
    );
    Some(map)
}

/// The opening tempo and the changes after it, within the limits of a song.
/// Extra changes merge where that moves the music least.
fn fit_tempo(
    opening: f32,
    events: impl IntoIterator<Item = (f32, f32)>,
    notes: &mut Vec<String>,
) -> (f32, Vec<TempoChange>) {
    let mut limited = false;
    let mut fit = |bpm: f32| {
        let safe = bpm.clamp(*BPM.start(), *BPM.end());
        // A file stores whole microseconds, so 300 BPM can read as 300.0001.
        limited |= (safe - bpm).abs() > 0.01;
        safe
    };
    let mut list = vec![(0., fit(opening))];
    for (beat, bpm) in events.into_iter().filter(|e| e.0 <= MAX_BEATS) {
        let bpm = fit(bpm);
        match list.last_mut() {
            Some(last) if beat <= last.0 => last.1 = bpm,
            _ => list.push((beat, bpm)),
        }
    }
    if limited {
        notes.push(format!(
            "Tempos were kept within {}–{} BPM",
            BPM.start(),
            BPM.end()
        ));
    }
    let before = list.len();
    let mut slack = 0.0005_f64;
    while list.len() > MAX_TEMPO_CHANGES + 1 {
        let mut extra = list.len() - MAX_TEMPO_CHANGES - 1;
        let mut out: Vec<(f32, f32)> = Vec::with_capacity(list.len());
        for (i, &(beat, bpm)) in list.iter().enumerate() {
            if extra > 0
                && let (Some(last), Some(next)) = (out.last_mut(), list.get(i + 1))
            {
                let (a, b) = (f64::from(beat - last.0), f64::from(next.0 - beat));
                let first = a * 60. / f64::from(last.1);
                let both = first + b * 60. / f64::from(bpm);
                // One tempo over both spans ends at the same second.
                let shared = (a + b) * 60. / both;
                if (first - a * 60. / shared).abs() <= slack {
                    last.1 = shared as f32;
                    extra -= 1;
                    continue;
                }
            }
            out.push((beat, bpm));
        }
        list = out;
        slack *= 2.;
    }
    if list.len() < before {
        notes.push(format!(
            "{} tempo changes were merged into {}",
            before - 1,
            list.len() - 1
        ));
    }
    let opening = list[0].1;
    let changes = list.into_iter().skip(1);
    (
        opening,
        changes
            .map(|(beat, bpm)| TempoChange {
                beat,
                bpm,
                ramp: false,
            })
            .collect(),
    )
}

/// Append tracks atomically, adopting the MIDI meter only for an empty project.
/// Anything a song cannot hold is left out and listed, and the music comes in.
/// Imports a file with its first beat at `beat`. The song keeps its tempo map.
pub fn import_at(project: &mut Project, bytes: &[u8], beat: f32) -> Result<Imported> {
    if beat <= 0. {
        return import(project, bytes);
    }
    let mut p = project.clone();
    let old = p.tracks.len();
    let cues = std::mem::take(&mut p.cues);
    let report = import(&mut p, bytes)?;
    for t in &mut p.tracks[old..] {
        for c in &mut *t.clips {
            c.start += beat;
        }
    }
    for c in &mut *p.cues {
        c.start += beat;
    }
    // An empty song would have taken the tempo and meter from the file.
    p.bpm = project.bpm;
    p.tempo = project.tempo.clone();
    p.meter = project.meter.clone();
    p.cues.extend(cues.iter().cloned());
    p.cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    p.validate()
        .context("It does not fit before the end of the timeline")?;
    *project = p;
    Ok(report)
}
pub fn import(project: &mut Project, bytes: &[u8]) -> Result<Imported> {
    let smf = Smf::parse(bytes)?;
    let Timing::Metrical(ppq) = smf.header.timing else {
        bail!("Use a beat-based MIDI file")
    };
    let ppq = u64::from(ppq.as_int());
    ensure!(
        smf.header.format != Format::Sequential && ppq > 0,
        "Use format 0 or 1 MIDI with PPQ timing"
    );
    let mut report = Imported::default();
    let mut p = project.clone();
    let mut tempos = BTreeMap::new();
    let mut keys = BTreeMap::new();
    let empty = p.tracks.is_empty();
    let old = p.tracks.len();
    if empty && let Some(meter) = import_meter(&smf, ppq, &mut report.notes) {
        p.meter = meter;
    }
    let ppq = ppq as f32;
    let mut late = 0;
    for events in smf.tracks {
        let mut name = String::new();
        let mut channels = BTreeMap::<u8, Channel>::new();
        let mut tick = 0u64;
        for event in events {
            tick += event.delta.as_int() as u64;
            match event.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(t)) if empty && t.as_int() > 0 => {
                    tempos.insert(tick, 60_000_000. / t.as_int() as f32);
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(n, minor))
                    if empty && (-7..=7).contains(&n) =>
                {
                    keys.insert(tick, key_name(n, minor));
                }
                TrackEventKind::Meta(MetaMessage::Lyric(s)) if tick as f32 / ppq < MAX_BEATS => {
                    p.cues.push(Cue::new(
                        tick as f32 / ppq,
                        String::from_utf8_lossy(s),
                        true,
                    ));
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
            for (_, starts) in ch.held {
                for held in starts {
                    ch.notes.push(note(held, tick, ppq))
                }
            }
            let all = ch.notes.len();
            ch.notes.retain(|n| n.start <= MAX_BEATS - 0.01);
            late += all - ch.notes.len();
            for n in &mut ch.notes {
                n.duration = n.duration.min(MAX_BEATS - n.start);
            }
            ch.controls.retain(|q| q.beat <= MAX_BEATS);
            if ch.notes.is_empty()
                && ch
                    .controls
                    .iter()
                    .all(|q| matches!(q.control, Control::Cc(101 | 100 | 6)))
            {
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
                .chain(ch.controls.iter().map(|q| q.beat))
                .fold(0., f32::max);
            let mut clip = Clip::new(&track.name, 0., p.meter.bar_end(p.meter.bar_before(end)));
            clip.notes = ch.notes.into();
            clip.controls = ch.controls.into();
            track.clips.push(clip);
            p.tracks.push(track);
        }
    }
    ensure!(p.tracks.len() > old, "No MIDI notes found");
    if empty {
        if let Some(k) = keys.remove(&0) {
            p.key = k
        }
        let opening = tempos.remove(&0).unwrap_or(p.bpm);
        let events = tempos
            .into_iter()
            .map(|(tick, bpm)| (tick as f32 / ppq, bpm));
        (p.bpm, *p.tempo) = fit_tempo(opening, events, &mut report.notes);
        for (tick, key) in keys {
            let beat = tick as f32 / ppq;
            if beat <= MAX_BEATS && p.keys.last().is_none_or(|k| k.beat < beat) {
                p.keys.push(KeyChange { beat, key });
            }
        }
        p.cues.sort_by(|x, y| x.start.total_cmp(&y.start));
        p.loop_end = p.beats()
    }
    if late > 0 {
        report.notes.push(format!(
            "{late} {} skipped",
            if late == 1 {
                "note past the end of the timeline was"
            } else {
                "notes past the end of the timeline were"
            }
        ));
    }
    p.validate()?;
    *project = p;
    Ok(report)
}
/// The tempo a file sets, if it sets one.
pub fn tempo(bytes: &[u8]) -> Option<(f32, Vec<TempoChange>)> {
    let smf = Smf::parse(bytes).ok()?;
    let mut events = smf.tracks.iter().flatten();
    if !events.any(|e| matches!(e.kind, TrackEventKind::Meta(MetaMessage::Tempo(_)))) {
        return None;
    }
    let mut p = Project::default();
    import(&mut p, bytes).ok()?;
    Some((p.bpm, p.tempo.to_vec()))
}
fn key_name(n: i8, minor: bool) -> String {
    let roots = if minor {
        [
            "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#", "G#", "D#", "A#",
        ]
    } else {
        [
            "Cb", "Gb", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#",
        ]
    };
    format!(
        "{} {}",
        roots[(n + 7) as usize],
        if minor { "minor" } else { "major" }
    )
}
fn signature(key: &str) -> Option<MetaMessage<'static>> {
    let mask = crate::editor::tools::scale(key)?;
    let k = key.trim().to_lowercase();
    let minor = k.ends_with("minor") || k.ends_with("min") || k.ends_with('m');
    let mut candidates =
        (-7..=7).filter(|&n| crate::editor::tools::scale(&key_name(n, minor)) == Some(mask));
    candidates
        .clone()
        .find(|&n| {
            key_name(n, minor)
                .split_whitespace()
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(k.split_whitespace().next().unwrap_or("")))
        })
        .or_else(|| candidates.next())
        .map(|n| MetaMessage::KeySignature(n, minor))
}
fn cc(n: u8, v: u8) -> MidiMessage {
    MidiMessage::Controller {
        controller: n.into(),
        value: v.into(),
    }
}
fn control_message(q: &ControlPoint, range: f32) -> MidiMessage {
    let v = (q.value * 127.).round() as u8;
    match q.control {
        Control::PitchBend => MidiMessage::PitchBend {
            bend: midly::PitchBend::from_f32(q.value / range),
        },
        Control::Pressure => MidiMessage::ChannelAftertouch { vel: v.into() },
        Control::Modulation => cc(1, v),
        Control::Expression => cc(11, v),
        Control::Sustain => cc(64, v),
        Control::Cc(n) => cc(n, v),
    }
}
/// Export a parallel MIDI file including song and performance events.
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
    let mut absolute = 0;
    let mut timed: Vec<_> = conductor
        .drain(..)
        .map(|e| {
            absolute += e.delta.as_int();
            (absolute, e)
        })
        .collect();
    let ticks = |b: f32| (b * PPQ as f32).round() as u32;
    let clock = p.clock();
    let mut last = 0.;
    for q in &p.tempo {
        if q.ramp {
            let mut b = last + 0.125;
            while b < q.beat {
                timed.push((
                    ticks(b),
                    meta(MetaMessage::Tempo(u24::new(
                        (60_000_000. / clock.bpm_at(b.into())).round() as u32,
                    ))),
                ));
                b += 0.125;
            }
        }
        timed.push((
            ticks(q.beat),
            meta(MetaMessage::Tempo(u24::new(
                (60_000_000. / q.bpm).round() as u32
            ))),
        ));
        last = q.beat;
    }
    for (beat, key) in std::iter::once((0., &p.key)).chain(p.keys.iter().map(|q| (q.beat, &q.key)))
    {
        if beat == 0. && key == "C major" && p.keys.is_empty() {
            continue;
        }
        if let Some(msg) = signature(key) {
            timed.push((ticks(beat), meta(msg)));
        }
    }
    for q in p.cues.iter().filter(|x| x.lyric) {
        timed.push((ticks(q.start), meta(MetaMessage::Lyric(q.text.as_bytes()))));
    }
    timed.sort_by_key(|x| x.0);
    prev = 0;
    for (at, mut e) in timed {
        e.delta = (at - prev).into();
        prev = at;
        conductor.push(e);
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
        let range = if t
            .clips
            .iter()
            .flat_map(|c| c.controls.iter())
            .any(|q| q.control == Control::PitchBend && q.value.abs() > 2.)
        {
            48.
        } else {
            2.
        };
        if range > 2. {
            for msg in [
                cc(101, 0),
                cc(100, 0),
                cc(6, 48),
                cc(101, 127),
                cc(100, 127),
            ] {
                times.push((0, 1, event(msg)));
            }
        }
        let mut busy = [0u32; 16];
        let mut notes = vec![];
        for c in &t.clips {
            for q in &c.controls {
                times.push((ticks(c.start + q.beat), 1, event(control_message(q, range))));
            }
            for n in &c.notes {
                let on = ((c.start + n.start) * PPQ as f32).round() as u32;
                let off = (((c.start + n.start + n.duration).min(c.end()) * PPQ as f32).round()
                    as u32)
                    .max(on + 1);
                notes.push((on, off, n));
            }
        }
        notes.sort_by_key(|x| x.0);
        let mut zone = false;
        // A slide starts at the pitch of the last note to begin before it.
        let (mut before, mut latest) = (None, None);
        for (on, off, n) in notes {
            let e = n.expression;
            if latest.is_some_and(|(at, _)| at < on) {
                before = latest;
            }
            latest = Some((on, n.pitch));
            let interval = match before {
                Some((_, from)) if e.articulation == Articulation::Slide => {
                    f32::from(from) - f32::from(n.pitch)
                }
                _ => 0.,
            };
            let member = if !e.is_default() {
                if !zone {
                    for msg in [
                        cc(101, 0),
                        cc(100, 6),
                        cc(6, 15),
                        cc(101, 127),
                        cc(100, 127),
                    ] {
                        times.push((
                            0,
                            1,
                            TrackEventKind::Midi {
                                channel: 0.into(),
                                message: msg,
                            },
                        ));
                    }
                    zone = true;
                }
                let i = (1..16)
                    .find(|&i| i != 9 && i != channel.as_int() as usize && busy[i] <= on)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Reduce simultaneous expressive voices to fit MIDI channels"
                        )
                    })?;
                busy[i] = off;
                let member = u4::new(i as u8);
                let send = |message| TrackEventKind::Midi {
                    channel: member,
                    message,
                };
                for msg in [
                    MidiMessage::ProgramChange {
                        program: preset.into(),
                    },
                    cc(101, 0),
                    cc(100, 0),
                    cc(6, 48),
                    cc(101, 127),
                    cc(100, 127),
                    cc(74, (127. * e.timbre).round() as u8),
                    cc(10, ((e.pan + 1.) * 63.5).round() as u8),
                    MidiMessage::ChannelAftertouch {
                        vel: ((127. * e.pressure).round() as u8).into(),
                    },
                ] {
                    times.push((on, 1, send(msg)));
                }
                let steps = if e.bend_from == e.bend_to && interval == 0. {
                    0
                } else {
                    (off - on - 1).min(32)
                };
                for j in 0..=steps {
                    let f = j as f32 / steps.max(1) as f32;
                    let bend = midly::PitchBend::from_f32(
                        ((e.bend_from + (e.bend_to - e.bend_from) * f + e.slide(interval, f))
                            / 48.)
                            .clamp(-1., 1.),
                    );
                    times.push((
                        on + (off - on - 1) * j / steps.max(1),
                        1,
                        send(MidiMessage::PitchBend { bend }),
                    ));
                }
                member
            } else {
                channel
            };
            let event = |message| TrackEventKind::Midi {
                channel: member,
                message,
            };
            let key = n.pitch.into();
            times.push((
                on,
                2,
                event(MidiMessage::NoteOn {
                    key,
                    vel: ((n.velocity * MAX_VELOCITY).round().max(1.) as u8).into(),
                }),
            ));
            times.push((off, 0, event(MidiMessage::NoteOff { key, vel: 0.into() })));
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

    /// One quarter note at beat 0, after these events.
    fn file(events: &[(u32, TrackEventKind<'static>)]) -> Result<Vec<u8>> {
        let mut smf = Smf::new(Header::new(
            Format::SingleTrack,
            Timing::Metrical(480.into()),
        ));
        let mut timed = vec![(0, key(60, 100)), (480, key(60, 0))];
        timed.extend_from_slice(events);
        timed.sort_by_key(|e| e.0);
        let mut last = 0;
        smf.tracks = vec![
            timed
                .into_iter()
                .map(|(tick, kind)| TrackEvent {
                    delta: (tick - std::mem::replace(&mut last, tick)).into(),
                    kind,
                })
                .collect(),
        ];
        let mut bytes = Vec::new();
        smf.write_std(&mut bytes)?;
        Ok(bytes)
    }
    fn midi(message: MidiMessage) -> TrackEventKind<'static> {
        TrackEventKind::Midi {
            channel: 0.into(),
            message,
        }
    }
    fn key(key: u8, vel: u8) -> TrackEventKind<'static> {
        midi(MidiMessage::NoteOn {
            key: key.into(),
            vel: vel.into(),
        })
    }
    fn meter(n: u8, power: u8) -> TrackEventKind<'static> {
        TrackEventKind::Meta(MetaMessage::TimeSignature(n, power, 24, 8))
    }

    #[test]
    fn unusable_meters_are_skipped_and_the_notes_stay() -> Result<()> {
        for (tick, n, power, label) in [
            (960, 3, 2, "3/4 at bar 1 was skipped"),
            (1, 3, 2, "3/4 at bar 1 was skipped"),
            (0, 0, 2, "0/4 at bar 1 was skipped"),
            (0, 4, 250, "Unreadable time signature at bar 1 was skipped"),
            (3840, 7, 5, "7/32 at bar 3 was skipped"),
            (3840, 40, 2, "40/4 at bar 3 was skipped"),
        ] {
            let mut p = Project::default();
            let report = import(&mut p, &file(&[(tick, meter(n, power))])?)?;
            assert_eq!(report.notes, [label]);
            assert_eq!(p.meter, MeterMap::default());
            assert_eq!(p.tracks[0].clips[0].notes.len(), 1);
        }
        let mut p = Project::default();
        let report = import(&mut p, &file(&[(0, meter(6, 5)), (0, meter(4, 2))])?)?;
        assert!(report.notes.is_empty());
        assert_eq!(p.meter.signature_at(0.), Signature::new(3, 16));
        Ok(())
    }

    #[test]
    fn tempos_and_notes_beyond_the_limits_still_import() -> Result<()> {
        let slow = TrackEventKind::Meta(MetaMessage::Tempo(3_000_000.into()));
        let mut p = Project::default();
        let far = 5000 * 480;
        let report = import(
            &mut p,
            &file(&[(0, slow), (far, key(64, 90)), (far + 480, key(64, 0))])?,
        )?;
        assert_eq!(p.bpm, 30.);
        assert_eq!(p.tracks[0].clips[0].notes.len(), 1);
        assert_eq!(report.notes.len(), 2);
        assert!(report.summary().unwrap().contains("1 note past"));
        Ok(())
    }

    #[test]
    fn a_long_exported_tempo_ramp_comes_back_on_time() -> Result<()> {
        let mut source = Project::default();
        let mut track = Track::new("Keys", Sound::Keys);
        let mut clip = Clip::new("Phrase", 0., 104.);
        clip.add(64, 100., 1., 0.9);
        track.clips.push(clip);
        source.tracks.push(track);
        source.bpm = 60.;
        source.tempo.push(TempoChange {
            beat: 100.,
            bpm: 180.,
            ramp: true,
        });
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ramp.mid");
        export(&source, &path)?;
        let mut p = Project::default();
        let report = import(&mut p, &std::fs::read(path)?)?;
        assert_eq!(report.notes.len(), 1);
        assert_eq!(p.tempo.len(), MAX_TEMPO_CHANGES);
        for beat in 0..100 {
            let gap = p.clock().seconds(beat.into()) - source.clock().seconds(beat.into());
            assert!(gap.abs() < 0.06, "{beat}: {gap}");
        }
        Ok(())
    }

    #[test]
    fn key_pressure_stays_on_its_own_note() -> Result<()> {
        let press = |key: u8, vel: u8| {
            midi(MidiMessage::Aftertouch {
                key: key.into(),
                vel: vel.into(),
            })
        };
        let mut p = Project::default();
        import(
            &mut p,
            &file(&[
                (0, key(67, 80)),
                (100, press(67, 127)),
                (200, press(67, 20)),
                (480, key(67, 0)),
            ])?,
        )?;
        let clip = &p.tracks[0].clips[0];
        assert!(clip.controls.is_empty());
        for n in &clip.notes {
            assert_eq!(n.expression.pressure, if n.pitch == 67 { 1. } else { 0. });
        }
        Ok(())
    }
}
