//! Musical time is measured in quarter notes, independent of meter and tempo.
mod automation;
mod channel_fx;
mod clip;
mod controller;
mod history;
mod ids;
mod instrument;
mod key;
mod lyrics;
mod meter;
mod routing;
mod shared;
mod tempo;
mod tone;
mod track;
mod treatment;

pub use automation::*;
pub use channel_fx::*;
pub use clip::*;
pub use controller::*;
pub use history::*;
pub use ids::{HexId, ObjectId};
pub use instrument::*;
pub use key::*;
pub use lyrics::*;
pub use meter::*;
pub use routing::{Routing, SENDS};
pub use shared::SharedList;
pub use tempo::*;
pub use tone::Tone;
pub use track::*;
pub use treatment::*;

use crate::files::Sample;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_BEATS: f32 = 4096.;
pub const MIN_NOTE_BEATS: f32 = 0.001;
pub const MAX_TRACKS: usize = 128;

/// A marker or lyric at an absolute quarter-note position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    #[serde(default)]
    pub id: ObjectId,
    pub start: f32,
    pub text: String,
    pub lyric: bool,
    /// Word or syllable timing. Empty until the line is timed.
    #[serde(default, skip_serializing_if = "SharedList::none")]
    pub words: SharedList<Word>,
    /// Quarter notes the line or section lasts. Zero when unknown.
    #[serde(default, skip_serializing_if = "zero")]
    pub length: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub singer: String,
}
pub(crate) fn zero(v: &f32) -> bool {
    *v == 0.
}
pub(crate) fn plain(v: &u8) -> bool {
    *v == 0
}
pub(crate) fn off(v: &bool) -> bool {
    !*v
}

/// A song snapshot with quarter-note timeline positions. Audio is stored separately
/// from the serialized project and referenced by sample index.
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
    /// The master's volume over time. It sets the level before the master effects.
    #[serde(default, skip_serializing_if = "Automation::is_empty")]
    pub master_automation: Automation,
    pub tracks: Vec<Track>,
    pub cues: SharedList<Cue>,
    /// Tempo changes after the opening `bpm`. Use `clock()` to convert time.
    #[serde(default, skip_serializing_if = "SharedList::none")]
    pub tempo: SharedList<TempoChange>,
    #[serde(default, skip_serializing_if = "SharedList::none")]
    pub keys: SharedList<KeyChange>,
    #[serde(default, skip_serializing_if = "ChannelFx::is_default")]
    pub master_fx: ChannelFx,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grooves: Vec<Groove>,
    /// Lines the licenses of borrowed recordings ask to publish with the song.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credits: Vec<String>,
    /// Knobs and faders of a MIDI controller that move the mixer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controllers: Vec<ControllerLink>,
    /// Linked phrases that are not in the arrangement at the moment.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<Clip>,
    /// Opaque optional metadata, carried through history, cloud and Save As.
    /// Only stable object IDs may be used for references in this namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Arc<serde_json::Map<String, serde_json::Value>>>,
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
            master_automation: Automation::default(),
            tracks: vec![],
            cues: SharedList::default(),
            tempo: SharedList::default(),
            keys: SharedList::default(),
            master_fx: ChannelFx::default(),
            grooves: vec![],
            credits: vec![],
            controllers: vec![],
            patterns: vec![],
            extensions: None,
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
    /// The automation of a track, or of `MASTER`.
    pub fn lanes(&self, i: usize) -> Option<&Automation> {
        match i {
            MASTER => Some(&self.master_automation),
            _ => self.tracks.get(i).map(|t| &t.automation),
        }
    }
    pub fn lanes_mut(&mut self, i: usize) -> Option<&mut Automation> {
        match i {
            MASTER => Some(&mut self.master_automation),
            _ => self.tracks.get_mut(i).map(|t| &mut t.automation),
        }
    }
    /// The master in the shape of a track, for the automation editor.
    pub fn master_track(&self) -> Track {
        let mut t = Track::new("Master", Sound::Audio);
        t.id = ObjectId(u64::MAX);
        t.volume_db = self.master_db;
        t.automation = self.master_automation.clone();
        t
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
            c.validate()?;
        }
        self.validate_time()?;
        self.master_fx.validate()?;
        self.master_automation.validate()?;
        ensure!(
            self.master_automation
                .lanes()
                .all(|l| l.target == AutomationTarget::Volume),
            "Only the master's volume can be automated"
        );
        ensure!(
            self.grooves.len() <= 64 && self.grooves.iter().all(Groove::valid),
            "Invalid groove"
        );
        ensure!(
            self.credits.len() <= 256 && self.credits.iter().all(|c| c.len() <= 1000),
            "Too many sample credits"
        );
        ensure!(
            self.controllers.len() <= MAX_LINKS
                && self.controllers.iter().all(ControllerLink::valid),
            "Invalid controller link"
        );
        ensure!(
            self.patterns.len() <= crate::edit::MAX_PATTERNS,
            "Too many patterns are out of the song. Delete one you don't need first"
        );
        ensure!(
            self.patterns
                .iter()
                .all(|c| c.sample.is_none() && c.takes.is_empty() && c.link.is_some()),
            "Invalid pattern"
        );
        let mut notes = 0;
        let mut clips = 0;
        for c in &self.patterns {
            notes += c.notes.len();
            c.check_shape()?;
            c.check_performance()?;
        }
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
            track.fx.validate()?;
            if let Some(tone) = &track.tone {
                tone.validate()?;
            }
            if let Some(s) = &track.sampler {
                ensure!(
                    track.sound != Sound::Audio,
                    "An instrument needs a MIDI track"
                );
                s.validate(self.samples.len())?;
            }
            ensure!(
                track
                    .frozen
                    .as_ref()
                    .is_none_or(|f| f.sample < self.samples.len()
                        && f.spans.len() <= 4096
                        && f.spans.iter().all(|s| s.sample < self.samples.len()))
                    && track.folder.len() <= 256
                    && track.swing.is_none_or(|s| (0.0..=1.).contains(&s))
                    && track.keyswitches.len() <= 32
                    && track.keyswitches.iter().all(|k| k.pitch < 128),
                "Invalid frozen audio, folder, swing or keyswitch"
            );
            for c in &track.clips {
                clips += 1;
                notes += c.notes.len();
                ensure!(
                    clips <= 4096 && notes <= 100_000,
                    "Project exceeds clip or note limit"
                );
                c.check_shape()?;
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
                c.time.validate()?;
                ensure!(
                    c.loop_region.is_none_or(|l| l.valid())
                        && c.takes.len() <= 64
                        && c.takes.iter().all(|t| t.sample < self.samples.len()
                            && t.name.len() <= 256
                            && t.rating <= 5
                            && (0.0..=8192.).contains(&t.offset)),
                    "Invalid loop region or take"
                );
                c.check_performance()?;
            }
        }
        Ok(())
    }
    /// Every stored reference into the sample pool. Anything that renumbers,
    /// drops or imports recordings must go through this.
    pub fn sample_refs(&mut self) -> Vec<&mut usize> {
        let mut refs = vec![];
        for t in &mut self.tracks {
            if t.clips.iter().any(|c| c.sample.is_some()) {
                for c in &mut t.clips {
                    refs.extend(&mut c.sample);
                    if !c.takes.is_empty() {
                        refs.extend(c.takes.iter_mut().map(|t| &mut t.sample));
                    }
                }
            }
            if let Some(s) = &mut t.sampler {
                refs.extend(s.zones.iter_mut().map(|z| &mut z.sample));
            }
            if let Some(f) = &mut t.frozen {
                refs.push(&mut f.sample);
                refs.extend(f.spans.iter_mut().map(|s| &mut s.sample));
            }
        }
        refs
    }
    /// Unique sample indices currently referenced by the song.
    pub fn used_sample_indices(&self) -> std::collections::BTreeSet<usize> {
        let mut used = std::collections::BTreeSet::new();
        for t in &self.tracks {
            for c in &t.clips {
                if let Some(i) = c.sample {
                    used.insert(i);
                }
                for take in &c.takes {
                    used.insert(take.sample);
                }
            }
            if let Some(s) = &t.sampler {
                for z in &s.zones {
                    used.insert(z.sample);
                }
            }
            if let Some(f) = &t.frozen {
                used.insert(f.sample);
                for span in &f.spans {
                    used.insert(span.sample);
                }
            }
        }
        used
    }
    /// The bars from the start to the end of the last clip.
    pub(crate) fn whole(&self) -> (f32, f32) {
        let last = self.meter.bar_before(self.beats());
        (0., self.meter.bar_end(last))
    }
    /// Older readers refuse songs exceeding the v5 track, insert, audio length,
    /// or multi-span frozen limits. Raise to reader 6 only when needed.
    pub(crate) fn needs_v6(&self) -> bool {
        self.tracks.len() > 48
            || self.tracks.iter().any(|t| {
                t.inserts.len() > 8 || t.frozen.as_ref().is_some_and(|f| !f.spans.is_empty())
            })
            || crate::files::used_audio(self).0 > 48_000 * 60 * 10
    }
    /// Older readers reject extra sends and new note fields, but silently
    /// discard parked patterns and hardware bindings. Protect both cases.
    pub(crate) fn needs_v5(&self) -> bool {
        self.extensions.is_some()
            || !self.master_automation.is_empty()
            || !self.controllers.is_empty()
            || !self.patterns.is_empty()
            || self.tracks.iter().any(|t| {
                t.routing.modern()
                    || t.tone.is_some()
                    || t.sampler
                        .as_ref()
                        .is_some_and(|s| s.zones.iter().any(|z| !z.name.is_empty()))
                    || t.inserts.iter().any(|slot| {
                        slot.preset.is_some() || slot.bends != crate::plugins::Bends::Auto
                    })
                    || t.clips.iter().any(|c| {
                        c.notes
                            .iter()
                            .any(|n| n.color != 0 || n.expression.glide != 1.)
                    })
            })
    }
    /// True when the song uses anything a format 3 reader would drop.
    pub(crate) fn modern(&self) -> bool {
        !self.tempo.is_empty()
            || !self.keys.is_empty()
            || !self.grooves.is_empty()
            || !self.credits.is_empty()
            || !self.controllers.is_empty()
            || !self.patterns.is_empty()
            || !self.master_fx.is_default()
            || self
                .cues
                .iter()
                .any(|c| !c.words.is_empty() || c.length != 0. || !c.singer.is_empty())
            || self.tracks.iter().any(Track::modern)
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
            p.cues.push(Cue::new(start, name, false));
        }
        p.tracks[1].clips.remove(0);
        p.tracks[2].clips.remove(2);
        p.tracks[3].clips.remove(0);
        p
    }
}
