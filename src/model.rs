mod automation;
mod meter;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routing {
    pub output: Option<usize>,
    pub sends: [(Option<usize>, f32); 2],
    pub duck: Option<usize>,
    pub amount: f32,
    pub release: f32,
}
impl Default for Routing {
    fn default() -> Self {
        Self {
            output: None,
            sends: [(None, 0.25); 2],
            duck: None,
            amount: 0.7,
            release: 0.2,
        }
    }
}
impl Project {
    pub fn remap(&mut self, f: impl Fn(usize) -> Option<usize>) {
        for t in &mut self.tracks {
            let r = &mut t.routing;
            r.output = r.output.and_then(&f);
            r.duck = r.duck.and_then(&f);
            for (dest, _) in &mut r.sends {
                *dest = dest.and_then(&f);
            }
        }
    }
    /// Dependencies are source-to-bus for audio and detector-to-target for ducking.
    pub fn order(&self) -> Option<Vec<usize>> {
        let n = self.tracks.len();
        if n > MAX_TRACKS {
            return None;
        }
        let mut deps = vec![0u64; n];
        for (i, t) in self.tracks.iter().enumerate() {
            let r = t.routing;
            if (t.bus && !t.clips.is_empty())
                || !(0.0..=1.).contains(&r.amount)
                || !(0.01..=5.).contains(&r.release)
            {
                return None;
            }
            for (dest, g) in r.sends.into_iter().chain([(r.output, 1.)]) {
                if !(0.0..=1.).contains(&g) {
                    return None;
                }
                if let Some(j) = dest {
                    if !self.tracks.get(j)?.bus {
                        return None;
                    }
                    deps[j] |= 1 << i;
                }
            }
            if let Some(j) = r.duck {
                self.tracks.get(j)?;
                deps[i] |= 1 << j;
            }
        }
        let mut done = 0u64;
        let mut order = Vec::new();
        while order.len() < n {
            let i = (0..n).find(|&i| done & (1 << i) == 0 && deps[i] & !done == 0)?;
            order.push(i);
            done |= 1 << i;
        }
        Some(order)
    }
}

pub use automation::*;
pub use meter::*;

use crate::files::Sample;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// Cheap immutable snapshots for undo, the renderer, proposals and the UI. A
// change copies the affected collection only. Serialized projects stay plain arrays.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SharedList<T>(Arc<Vec<T>>);
impl<T> From<Vec<T>> for SharedList<T> {
    fn from(items: Vec<T>) -> Self {
        Self(Arc::new(items))
    }
}
impl<T> Default for SharedList<T> {
    fn default() -> Self {
        Vec::new().into()
    }
}
impl<T: PartialEq> PartialEq for SharedList<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}
impl<T> std::ops::Deref for SharedList<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T: Clone> std::ops::DerefMut for SharedList<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}
impl<'a, T> IntoIterator for &'a SharedList<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a, T: Clone> IntoIterator for &'a mut SharedList<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

pub const MAX_BEATS: f32 = 4096.;
pub const MIN_NOTE_BEATS: f32 = 0.001;
pub const MAX_TRACKS: usize = 48;
pub fn drum_rows(clip: &Clip) -> Vec<(u8, String)> {
    let mut rows: Vec<_> = DRUMS.iter().map(|(k, s)| (*k, s.to_string())).collect();
    let mut present = [false; 256];
    for &(pitch, _) in &DRUMS {
        present[pitch as usize] = true;
    }
    for n in &clip.notes {
        if !present[n.pitch as usize] {
            present[n.pitch as usize] = true;
            rows.push((
                n.pitch,
                match n.pitch {
                    35 => "Kick 2".into(),
                    40 => "Snare 2".into(),
                    47 => "Perc".into(),
                    51 => "Ride".into(),
                    70 => "Shaker".into(),
                    n => format!("Hit {n}"),
                },
            ));
        }
    }
    rows
}
pub const DRUMS: [(u8, &str); 8] = [
    (36, "Kick"),
    (38, "Snare"),
    (39, "Clap"),
    (42, "Hat"),
    (46, "Open hat"),
    (45, "Tom"),
    (37, "Rim"),
    (49, "Crash"),
];
pub fn pitch_name(n: u8) -> String {
    format!(
        "{}{}",
        [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"
        ][n as usize % 12],
        n as i16 / 12 - 1
    )
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    Keys,
    Bass,
    Pad,
    Pluck,
    Lead,
    Bell,
    Drums,
    Audio,
}
impl Sound {
    pub const SYNTHS: [Self; 7] = [
        Self::Keys,
        Self::Bass,
        Self::Pad,
        Self::Pluck,
        Self::Lead,
        Self::Bell,
        Self::Drums,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Keys => "Electric keys",
            Self::Bass => "Sub bass",
            Self::Pad => "Silk pad",
            Self::Pluck => "Plucked strings",
            Self::Lead => "Saw lead",
            Self::Bell => "Glass bell",
            Self::Drums => "Drum machine",
            Self::Audio => "Audio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub pitch: u8,
    pub start: f32,
    pub duration: f32,
    pub velocity: f32,
}
impl Note {
    pub fn new(pitch: u8, start: f32, duration: f32, velocity: f32) -> Self {
        Self {
            pitch,
            start,
            duration,
            velocity,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    #[serde(default)]
    pub id: ObjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[u8; 3]>,
    pub name: String,
    pub start: f32,
    pub length: f32,
    #[serde(default)]
    pub notes: SharedList<Note>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub sample: Option<usize>,
    #[serde(default)]
    pub offset: f32,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub semitones: f32,
    #[serde(default)]
    pub fade_in: f32,
    #[serde(default)]
    pub fade_out: f32,
}
impl Clip {
    pub fn new(name: &str, start: f32, length: f32) -> Self {
        Self {
            id: ObjectId::new(),
            tint: None,
            name: name.into(),
            start,
            length,
            notes: SharedList::default(),
            muted: false,
            sample: None,
            offset: 0.,
            reverse: false,
            repeat: false,
            gain_db: 0.,
            semitones: 0.,
            fade_in: 0.,
            fade_out: 0.,
        }
    }
    pub fn end(&self) -> f32 {
        self.start + self.length
    }
    pub fn add(&mut self, pitch: u8, start: f32, duration: f32, velocity: f32) {
        self.notes.push(Note::new(pitch, start, duration, velocity))
    }
}
// Identity is independent of musical equality (dirty state and proposal matching).
#[derive(Clone, Copy, Debug, Default)]
pub struct ObjectId(pub u64);
impl ObjectId {
    pub fn new() -> Self {
        loop {
            let n = getrandom::u64().expect("system randomness");
            if n != 0 {
                return Self(n);
            }
        }
    }
}
impl Serialize for ObjectId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{:016x}", self.0))
    }
}
impl<'de> Deserialize<'de> for ObjectId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() != 16 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(serde::de::Error::custom("expected 16 hex digits"));
        }
        u64::from_str_radix(&s, 16)
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}
impl PartialEq for ObjectId {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    #[serde(default)]
    pub bus: bool,
    #[serde(default)]
    pub routing: Routing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[u8; 3]>,
    #[serde(default)]
    pub id: ObjectId,
    pub name: String,
    pub sound: Sound,
    pub clips: SharedList<Clip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_color: Option<[u8; 3]>,
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub cutoff: f32,
    pub drive: f32,
    pub delay: f32,
    pub space: f32,
    #[serde(default, skip_serializing_if = "Automation::is_empty")]
    pub automation: Automation,
    #[serde(default, skip_serializing_if = "rack_empty")]
    pub inserts: SharedList<crate::plugins::Slot>,
}
fn rack_empty(rack: &SharedList<crate::plugins::Slot>) -> bool {
    rack.is_empty()
}
impl Track {
    pub(crate) fn duplicate_channel(&self) -> Self {
        let mut t = self.clone();
        t.id = ObjectId::new();
        for c in &mut t.clips {
            c.id = ObjectId::new()
        }
        for l in &mut t.automation.0 {
            l.id = ObjectId::new()
        }
        for i in &mut t.inserts {
            i.id = ObjectId::new()
        }
        t
    }
    pub(crate) fn channel_id(&self) -> u64 {
        self.id.0
    }
    pub fn same_identity(&self, other: &Self) -> bool {
        self.id.0 == other.id.0
    }
    // A shared boundary is valid. The single-lane editor must never hide an
    // existing region by stacking a new one over it. Preserve imports verbatim.
    pub fn fits(&self, start: f32, length: f32, moving: Option<usize>) -> bool {
        !self.bus
            && start >= 0.
            && length >= 0.01
            && start + length <= MAX_BEATS
            && self
                .clips
                .iter()
                .enumerate()
                .all(|(i, c)| Some(i) == moving || c.end() <= start || c.start >= start + length)
    }
    pub fn new(name: &str, sound: Sound) -> Self {
        Self {
            id: ObjectId::new(),
            bus: false,
            routing: Routing::default(),
            tint: None,
            name: name.into(),
            sound,
            clips: SharedList::default(),
            strip_color: None,
            volume_db: -6.,
            pan: 0.,
            mute: false,
            solo: false,
            cutoff: 18000.,
            drive: 0.,
            delay: 0.,
            space: 0.,
            automation: Automation::default(),
            inserts: SharedList::default(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    #[serde(default)]
    pub id: ObjectId,
    pub start: f32,
    pub text: String,
    pub lyric: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub bpm: f32,
    #[serde(default)]
    pub meter: MeterMap,
    pub key: String,
    pub swing: f32,
    pub repeat: bool,
    pub loop_start: f32,
    pub loop_end: f32,
    pub master_db: f32,
    pub tracks: Vec<Track>,
    pub cues: SharedList<Cue>,
    #[serde(skip)]
    pub samples: Vec<Arc<Sample>>,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            bpm: 100.,
            meter: MeterMap::default(),
            key: "C major".into(),
            swing: 0.,
            repeat: false,
            loop_start: 0.,
            loop_end: 16.,
            master_db: 0.,
            tracks: vec![],
            cues: SharedList::default(),
            samples: vec![],
        }
    }
}
impl Project {
    pub fn beats(&self) -> f32 {
        self.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(Clip::end)
            .fold(self.meter.bar_start(2), f32::max)
    }
    pub fn validate(&self) -> Result<()> {
        self.meter.validate()?;
        ensure!(self.order().is_some(), "Invalid routing or feedback loop");
        ensure!(
            self.name.len() <= 256 && self.key.len() <= 64,
            "Title or key too long"
        );
        ensure!(
            (30.0..=300.).contains(&self.bpm)
                && (0.0..=1.).contains(&self.swing)
                && (-60.0..=12.).contains(&self.master_db),
            "Invalid tempo, swing or master gain"
        );
        ensure!(
            self.loop_start >= 0.
                && self.loop_end >= self.loop_start + 0.25
                && self.loop_end <= MAX_BEATS,
            "Invalid loop range"
        );
        ensure!(
            self.tracks.len() <= MAX_TRACKS && self.cues.len() <= 4096,
            "Project exceeds track or cue limit"
        );
        for c in &self.cues {
            ensure!(
                (0.0..=MAX_BEATS).contains(&c.start) && c.text.len() <= 4096,
                "Invalid cue"
            )
        }
        let mut notes = 0;
        let mut clips = 0;
        for track in &self.tracks {
            track.automation.validate()?;
            crate::plugins::validate(track)?;
            ensure!(
                track.name.len() <= 256
                    && (-60.0..=12.).contains(&track.volume_db)
                    && (-1.0..=1.).contains(&track.pan),
                "Invalid track name or mix"
            );
            ensure!(
                (40.0..=20000.).contains(&track.cutoff)
                    && [track.drive, track.delay, track.space]
                        .iter()
                        .all(|x| (0.0..=1.).contains(x)),
                "Invalid effect setting"
            );
            for c in &track.clips {
                clips += 1;
                notes += c.notes.len();
                ensure!(
                    clips <= 4096 && notes <= 100_000,
                    "Project exceeds clip or note limit"
                );
                ensure!(
                    c.name.len() <= 256
                        && c.start >= 0.
                        && c.length >= 0.01
                        && c.end() <= MAX_BEATS,
                    "Invalid clip or beyond 4096 quarter notes"
                );
                ensure!(
                    (track.sound == Sound::Audio) == c.sample.is_some(),
                    "Wrong clip type for track"
                );
                if let Some(i) = c.sample {
                    ensure!(
                        i < self.samples.len() && c.notes.is_empty(),
                        "Missing audio sample"
                    );
                    ensure!(
                        [c.offset, c.fade_in, c.fade_out]
                            .iter()
                            .all(|s| (0.0..=8192.).contains(s))
                            && (-60.0..=12.).contains(&c.gain_db)
                            && (-36.0..=36.).contains(&c.semitones),
                        "Invalid sample settings"
                    );
                }
                for n in &c.notes {
                    ensure!(
                        n.pitch < 128
                            && n.start >= 0.
                            && n.start < c.length
                            && (MIN_NOTE_BEATS..=MAX_BEATS).contains(&n.duration)
                            && (0.0..=1.).contains(&n.velocity),
                        "Invalid note in {}",
                        c.name
                    );
                }
            }
        }
        Ok(())
    }
    pub fn demo() -> Self {
        let mut p = Self {
            name: "Afterglow".into(),
            bpm: 96.,
            key: "F minor".into(),
            swing: 0.18,
            loop_end: 32.,
            repeat: true,
            ..Self::default()
        };
        let mut keys = Track::new("Velvet keys", Sound::Keys);
        keys.space = 0.28;
        keys.pan = -0.16;
        let mut bass = Track::new("Round bass", Sound::Bass);
        bass.drive = 0.18;
        let mut kit = Track::new("Lo-fi kit", Sound::Drums);
        kit.volume_db = -3.;
        let mut bell = Track::new("Glass motif", Sound::Bell);
        bell.delay = 0.33;
        bell.space = 0.3;
        bell.pan = 0.22;
        bell.volume_db = -8.;
        let mut pad = Track::new("Air", Sound::Pad);
        pad.space = 0.55;
        pad.volume_db = -12.;
        for (i, chord) in [
            [53, 56, 60, 63],
            [49, 53, 56, 60],
            [51, 55, 58, 62],
            [48, 51, 55, 58],
        ]
        .into_iter()
        .enumerate()
        {
            let start = i as f32 * 8.;
            let mut harmony = Clip::new(["Fm7", "Dbmaj7", "Ebmaj7", "Cm7"][i], start, 8.);
            let mut low = Clip::new("Pocket", start, 8.);
            let mut beat = Clip::new(if i == 3 { "Turnaround" } else { "Dust" }, start, 8.);
            let mut air = Clip::new("Bloom", start, 8.);
            for (k, n) in chord.into_iter().enumerate() {
                for (b, d, v) in [(0., 2.6, 0.72), (3.5, 1.8, 0.55), (6., 1.65, 0.62)] {
                    harmony.add(n, b + k as f32 * 0.018, d, v);
                }
                air.add(n + 12, 0., 7.9, 0.5);
            }
            for (b, d, n) in [
                (0., 1.25, 0),
                (1.75, 0.6, 12),
                (3., 0.7, 7),
                (4., 1.5, 0),
                (6.5, 0.45, 12),
                (7.25, 0.48, 7),
            ] {
                low.add(chord[0] - 12 + n, b, d, 0.8);
            }
            for j in 0..32 {
                let b = j as f32 / 4.;
                if [0, 6, 11, 16, 19, 26].contains(&j) {
                    beat.add(36, b, 0.25, 0.92)
                }
                if j % 8 == 4 {
                    beat.add(38, b, 0.25, 0.75)
                }
                if j % 2 == 0 || j % 16 == 13 {
                    beat.add(
                        if j == 30 { 46 } else { 42 },
                        b,
                        0.2,
                        if j % 4 == 0 { 0.46 } else { 0.3 },
                    )
                }
                if i == 3 && j >= 29 {
                    beat.add(39, b, 0.2, 0.35)
                }
            }
            let mut top = Clip::new("Answer", start + 2., 6.);
            for (j, n) in [2, 3, 2, 1, 0, 1, 2].into_iter().enumerate() {
                top.add(
                    chord[n] + 12,
                    [0., 0.75, 1., 2.5, 3.75, 4.5, 5.][j],
                    0.58,
                    0.6,
                );
            }
            keys.clips.push(harmony);
            bass.clips.push(low);
            kit.clips.push(beat);
            if i != 2 {
                bell.clips.push(top)
            }
            if i > 0 {
                pad.clips.push(air)
            }
        }
        p.tracks = vec![keys, bass, kit, bell, pad];
        for (start, name) in [(0., "Intro"), (8., "Verse"), (16., "Break"), (24., "Hook")] {
            p.cues.push(Cue {
                id: crate::model::ObjectId::new(),
                start,
                text: name.into(),
                lyric: false,
            });
        }
        p.tracks[1].clips.remove(0);
        p.tracks[2].clips.remove(2);
        p.tracks[3].clips.remove(0);
        p
    }
}

#[derive(Default, Clone, Copy)]
pub struct Selection {
    pub track: usize,
    pub clip: Option<usize>,
    pub note: Option<usize>,
}
#[derive(Default)]
pub struct EditorSelection {
    pub primary: Selection,
    pub notes: std::collections::BTreeSet<usize>,
    pub clips: std::collections::BTreeSet<(usize, usize)>,
}
impl From<Selection> for EditorSelection {
    fn from(primary: Selection) -> Self {
        Self {
            primary,
            ..Default::default()
        }
    }
}
#[derive(Default)]
pub struct History {
    before: Vec<(Project, EditorSelection, Option<u64>)>,
    after: Vec<(Project, EditorSelection, Option<u64>)>,
    grouping: bool,
    marker: Option<u64>,
}
impl History {
    /// Mark the next recorded edit. IDs are local to this process and never imported.
    pub fn mark_edit(&mut self) -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.marker = Some(id);
        self.finish();
        id
    }
    pub fn cancel_marker(&mut self) {
        self.marker = None;
    }
    pub fn undo_count(&self, id: u64) -> Option<usize> {
        self.before
            .iter()
            .rev()
            .position(|step| step.2 == Some(id))
            .map(|n| n + 1)
    }

    pub fn record(&mut self, old: Project, selection: impl Into<EditorSelection>, group: bool) {
        if !self.grouping || !group {
            if self.before.len() >= 64 {
                self.before.remove(0);
            }
            self.before
                .push((old, selection.into(), self.marker.take()));
        }
        self.grouping = group;
        self.after.clear();
    }
    pub fn finish(&mut self) {
        self.grouping = false
    }
    /// Saving a copy assigns its identity outside the edit history. Carry it
    /// across musical undo and redo, preserving explicit edits to other titles.
    pub fn rename_copy(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        for (step, _, _) in self.before.iter_mut().chain(&mut self.after) {
            if step.name == old {
                new.clone_into(&mut step.name);
            }
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.after.is_empty()
    }
    pub fn step(
        &mut self,
        project: &mut Project,
        selection: impl Into<EditorSelection>,
        redo: bool,
    ) -> Option<EditorSelection> {
        self.finish();
        let (from, to) = if redo {
            (&mut self.after, &mut self.before)
        } else {
            (&mut self.before, &mut self.after)
        };
        let (p, restore, marker) = from.pop()?;
        to.push((std::mem::replace(project, p), selection.into(), marker));
        Some(restore)
    }
}

impl Project {
    pub(crate) fn identify(&mut self, bytes: &[u8], legacy: bool) {
        use sha2::{Digest, Sha256};
        let seed = Sha256::digest(bytes);
        let mut seen = std::collections::HashSet::new();
        let mut assign = |id: &mut ObjectId, path: String| {
            if !legacy && id.0 != 0 && seen.insert(id.0) {
                return;
            }
            for nonce in 0u64.. {
                let hash = Sha256::new()
                    .chain_update(seed)
                    .chain_update(format!("{path}/{nonce}"))
                    .finalize();
                id.0 = u64::from_be_bytes(hash[..8].try_into().unwrap());
                if id.0 != 0 && seen.insert(id.0) {
                    break;
                }
            }
        };
        for (i, t) in self.tracks.iter_mut().enumerate() {
            assign(&mut t.id, format!("track/{i}"));
            for (j, c) in t.clips.iter_mut().enumerate() {
                assign(&mut c.id, format!("track/{i}/clip/{j}"))
            }
            for (j, l) in t.automation.0.iter_mut().enumerate() {
                assign(&mut l.id, format!("track/{i}/lane/{j}"))
            }
            for (j, s) in t.inserts.iter_mut().enumerate() {
                assign(&mut s.id, format!("track/{i}/insert/{j}"))
            }
        }
        for (i, c) in self.cues.iter_mut().enumerate() {
            assign(&mut c.id, format!("cue/{i}"))
        }
    }
}
