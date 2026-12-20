//! Musical time is measured in quarter notes, independent of meter and tempo.
mod automation;
mod clip;
mod history;
mod ids;
mod meter;
mod routing;
mod shared;
mod track;

pub use automation::*;
pub use clip::*;
pub use history::*;
pub use ids::ObjectId;
pub use meter::*;
pub use routing::Routing;
pub use shared::SharedList;
pub use track::*;

use crate::files::Sample;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_BEATS: f32 = 4096.;
pub const MIN_NOTE_BEATS: f32 = 0.001;
pub const MAX_TRACKS: usize = 48;

/// A marker or lyric at an absolute quarter-note position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    #[serde(default)]
    pub id: ObjectId,
    pub start: f32,
    pub text: String,
    pub lyric: bool,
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
