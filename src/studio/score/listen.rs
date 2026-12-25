//! Recordings read as notes. Each recording is heard once in the background and
//! its notes are placed through every clip's trim, loop, stretch and pitch, so
//! moving a clip or changing the tempo never listens again.
use super::*;
use crate::{
    dsp::{
        Cancel,
        drums::drums,
        stretch::Place,
        transcribe::{Heard, guitar, transcribe},
    },
    files::Sample,
    model::{Clock, Note, SharedList},
};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, Once, PoisonError, Weak},
    time::{Duration, Instant},
};

type Notes = Arc<[Heard]>;
/// A closed window or a part switched off stops the work it asked for.
const WANTED: Duration = Duration::from_millis(1500);
/// Beats between two notes that a reader should not see as a rest.
const BREATH: f32 = 0.3;

/// What to listen for in a recording.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Notes,
    Guitar,
    Hits,
}
struct Job {
    source: Weak<Sample>,
    kind: Kind,
    asked: Instant,
    notes: Option<Notes>,
}
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
static ADDED: Condvar = Condvar::new();
impl Job {
    fn is(&self, source: &Weak<Sample>, kind: Kind) -> bool {
        self.kind == kind && self.source.ptr_eq(source)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The notes of a recording, from memory if any copy of it was heard before.
/// Phones reload a song for each request, so the audio itself is the key.
fn hear(sample: &Sample, kind: Kind, cancel: Cancel) -> Option<Notes> {
    static KNOWN: Mutex<Vec<(String, Kind, Notes)>> = Mutex::new(Vec::new());
    static TURN: Mutex<()> = Mutex::new(());
    let key = (sample.encoded_len() > 0).then(|| sample.source_hash());
    let known = || {
        let mut list = lock(&KNOWN);
        let i = list
            .iter()
            .position(|k| Some(k.0.as_str()) == key && k.1 == kind)?;
        let hit = list.remove(i);
        list.push(hit.clone());
        Some(hit.2)
    };
    if let Some(notes) = known() {
        return Some(notes);
    }
    // One recording already uses every spare core. The next may be the same one.
    let _turn = lock(&TURN);
    if let Some(notes) = known() {
        return Some(notes);
    }
    let listener = match kind {
        Kind::Notes => transcribe,
        Kind::Guitar => guitar,
        Kind::Hits => drums,
    };
    let notes: Notes = listener(&sample.frames, sample.rate, cancel)?.into();
    if let Some(key) = key {
        let mut list = lock(&KNOWN);
        if list.len() >= 512 {
            list.remove(0);
        }
        list.push((key.to_owned(), kind, notes.clone()));
    }
    Some(notes)
}

fn work() {
    let mut jobs = lock(&JOBS);
    loop {
        jobs.retain(|j| j.source.strong_count() > 0);
        let next = jobs
            .iter()
            .find(|j| j.notes.is_none() && j.asked.elapsed() < WANTED)
            .and_then(|j| Some((j.source.upgrade()?, j.kind)));
        let Some((sample, kind)) = next else {
            jobs = ADDED.wait(jobs).unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        drop(jobs);
        let source = Arc::downgrade(&sample);
        let stop = || {
            !lock(&JOBS)
                .iter()
                .any(|j| j.is(&source, kind) && j.asked.elapsed() < WANTED)
        };
        // One unreadable recording must not end every later request.
        let heard =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hear(&sample, kind, &stop)));
        let notes = heard.unwrap_or_else(|_| Some(Notes::default()));
        jobs = lock(&JOBS);
        if let Some(notes) = notes
            && let Some(job) = jobs.iter_mut().find(|j| j.is(&source, kind))
        {
            job.notes = Some(notes);
        }
    }
}

/// The notes of a recording, or None while it is still being heard.
fn poll(sample: &Arc<Sample>, kind: Kind) -> Option<Notes> {
    static START: Once = Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("Vibe listening".into())
            .spawn(work);
    });
    let source = Arc::downgrade(sample);
    let now = Instant::now();
    let mut jobs = lock(&JOBS);
    if let Some(job) = jobs.iter_mut().find(|j| j.is(&source, kind)) {
        job.asked = now;
        if job.notes.is_some() {
            return job.notes.clone();
        }
    } else {
        jobs.push(Job {
            source,
            kind,
            asked: now,
            notes: None,
        });
    }
    ADDED.notify_one();
    None
}

fn recording<'a>(p: &'a Project, c: &Clip) -> Option<&'a Arc<Sample>> {
    p.samples.get(c.sample?)
}
pub(super) fn has_recording(p: &Project, t: &Track) -> bool {
    t.clips.iter().any(|c| recording(p, c).is_some())
}

/// A track with its recordings written out, and what that was made from.
pub(super) struct Reading {
    clips: SharedList<Clip>,
    clock: Clock,
    kind: Kind,
    notes: Vec<Option<Notes>>,
    pub track: Track,
}

/// Brings a part up to date. Blocks only when `wait` is set, off the interface.
pub(super) fn update(
    part: &mut Part,
    p: &Project,
    t: &Track,
    clock: &Clock,
    muted: bool,
    wait: bool,
) {
    part.listening = false;
    if !part.on || !has_recording(p, t) {
        return;
    }
    let mut listening = false;
    let mut read = |kind: Kind| -> Vec<Option<Notes>> {
        let heard = t.clips.iter().map(|c| {
            let sample = recording(p, c).filter(|_| muted || !c.muted)?;
            let notes = if wait {
                hear(sample, kind, &|| false)
            } else {
                poll(sample, kind)
            };
            listening |= notes.is_none();
            notes
        });
        heard.collect()
    };
    let mut kind = if part.clef == Clef::Percussion {
        Kind::Hits
    } else if part.instrument == "Guitar" {
        Kind::Guitar
    } else {
        Kind::Notes
    };
    let mut notes = read(kind);
    // Nobody said what this recording is, so hear whether it is a drum kit.
    let hits = (part.auto && part.instrument == Sound::Audio.name()).then(|| read(Kind::Hits));
    part.listening = listening;
    if listening {
        return;
    }
    if let Some(hits) = hits {
        let count = |n: &[Option<Notes>]| n.iter().flatten().map(|n| n.len()).sum::<usize>();
        // Toms and ringing drums can leave a few notes too.
        if count(&hits) > count(&notes) * 4 {
            (kind, notes) = (Kind::Hits, hits);
            let &(name, clef, shift) = PARTS.iter().find(|p| p.1 == Clef::Percussion).unwrap();
            (part.instrument, part.clef, part.shift) = (name.into(), clef, shift);
            part.auto = false;
        }
    }
    let same = |a: &Option<Notes>, b: &Option<Notes>| match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    if part.heard.as_ref().is_some_and(|r| {
        r.clips == t.clips
            && r.clock == *clock
            && r.kind == kind
            && r.notes.len() == notes.len()
            && r.notes.iter().zip(&notes).all(|(a, b)| same(a, b))
    }) {
        return;
    }
    let mut track = t.clone();
    let clips = t.clips.iter().zip(&notes).map(|(c, heard)| {
        let mut c = c.clone();
        if let (Some(heard), Some(sample)) = (heard, recording(p, &c)) {
            c.notes = place(&c, sample, heard, kind, clock).into();
        }
        c
    });
    track.clips = clips.collect::<Vec<_>>().into();
    if part.auto && has_notes(&track) {
        part.clef = fitting(&track, part.instrument == "Piano");
        part.auto = false;
    }
    part.heard = Some(Arc::new(Reading {
        clips: t.clips.clone(),
        clock: clock.clone(),
        kind,
        notes,
        track,
    }));
}

/// Where a clip sounds each note of its recording, in beats from its start.
fn place(c: &Clip, sample: &Arc<Sample>, heard: &[Heard], kind: Kind, clock: &Clock) -> Vec<Note> {
    let start = c.start as f64;
    let first = clock.seconds(start);
    let end = clock.span(start, start + c.length as f64);
    let place = Place::new(sample, c, clock, end);
    let beat = |t: f64| (clock.beat(first + t) - start) as f32;
    let mut out = Vec::with_capacity(heard.len());
    for h in heard {
        // A snare played higher is still the snare.
        let shift = if kind == Kind::Hits { 0. } else { place.pitch };
        let pitch = (h.pitch as f32 + shift).round();
        if !(0. ..=127.).contains(&pitch) {
            continue;
        }
        for (a, b) in place.times(h.start as f64, h.end as f64) {
            let a = beat(a).max(0.);
            let b = beat(b).min(c.length);
            if b > a {
                out.push(Note::new(pitch as u8, a, b - a, h.level.clamp(0.05, 1.)));
            }
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    if kind == Kind::Hits {
        return out;
    }
    // Singers breathe and strings ring on. Readers expect the written rhythm,
    // so a release close to the next attack meets it.
    let starts: Vec<_> = out.iter().map(|n| n.start).collect();
    for n in &mut out {
        let end = n.start + n.duration;
        let from = starts.partition_point(|&s| s <= (end - BREATH).max(n.start + 0.1));
        if let Some(&next) = starts[from..]
            .iter()
            .take_while(|&&s| s < end + BREATH)
            .min_by(|a, b| (*a - end).abs().total_cmp(&(*b - end).abs()))
        {
            n.duration = next - n.start;
        }
    }
    out
}
