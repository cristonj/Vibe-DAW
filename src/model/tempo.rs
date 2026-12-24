//! Tempo over time. `Project::bpm` is the opening tempo. Changes either jump or
//! glide linearly in BPM from the preceding value. Convert musical time to
//! seconds only through [`Clock`], never by dividing by a single BPM.
use super::*;

pub const BPM: std::ops::RangeInclusive<f32> = 30.0..=300.;
pub const MAX_TEMPO_CHANGES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempoChange {
    pub beat: f32,
    pub bpm: f32,
    /// Glide from the preceding tempo so this BPM is reached at `beat`.
    #[serde(default)]
    pub ramp: bool,
}

/// The song's key from an absolute quarter-note position onwards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyChange {
    pub beat: f32,
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    beat: f64,
    second: f64,
    bpm: f64,
    /// BPM added per quarter note.
    slope: f64,
}

/// A snapshot that converts between quarter notes and seconds. Cheap to clone
/// and safe to use on the audio thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Clock(Arc<[Span]>);

impl Clock {
    pub fn new(bpm: f32, changes: &[TempoChange]) -> Self {
        let mut spans = vec![Span {
            beat: 0.,
            second: 0.,
            bpm: bpm as f64,
            slope: 0.,
        }];
        for c in changes {
            let beat = c.beat as f64;
            let last = spans.last_mut().unwrap();
            if c.ramp && beat > last.beat {
                last.slope = (c.bpm as f64 - last.bpm) / (beat - last.beat);
            }
            let next = Span {
                beat,
                second: last.second + last.seconds(beat - last.beat),
                bpm: c.bpm as f64,
                slope: 0.,
            };
            if beat <= last.beat {
                *last = next;
            } else {
                spans.push(next);
            }
        }
        Self(spans.into())
    }
    pub fn seconds(&self, beat: f64) -> f64 {
        let s = &self.0[self.0.partition_point(|s| s.beat <= beat).max(1) - 1];
        s.second + s.seconds(beat - s.beat)
    }
    pub fn beat(&self, second: f64) -> f64 {
        let s = &self.0[self.0.partition_point(|s| s.second <= second).max(1) - 1];
        let t = second - s.second;
        s.beat
            + if s.slope.abs() < 1e-9 {
                t * s.bpm / 60.
            } else {
                s.bpm * ((s.slope * t / 60.).exp() - 1.) / s.slope
            }
    }
    pub fn bpm_at(&self, beat: f64) -> f64 {
        let s = &self.0[self.0.partition_point(|s| s.beat <= beat).max(1) - 1];
        s.bpm + s.slope * (beat - s.beat).max(0.)
    }
    /// Seconds between two positions.
    pub fn span(&self, from: f64, to: f64) -> f64 {
        self.seconds(to) - self.seconds(from)
    }
    /// True when one BPM applies to the whole song.
    pub fn constant(&self) -> bool {
        self.0.len() == 1
    }
    /// Beats where the tempo changes, excluding the opening.
    pub fn changes(&self) -> impl Iterator<Item = f64> + '_ {
        self.0.iter().skip(1).map(|s| s.beat)
    }
}

impl Span {
    fn seconds(&self, beats: f64) -> f64 {
        if self.slope.abs() < 1e-9 || beats < 0. {
            beats * 60. / self.bpm
        } else {
            60. / self.slope * (1. + self.slope * beats / self.bpm).ln()
        }
    }
}

impl Project {
    pub fn clock(&self) -> Clock {
        Clock::new(self.bpm, &self.tempo)
    }
    /// Which point sets the tempo heard at a beat: an index into `tempo`, or
    /// `None` for the opening. On the way into a ramp, that is where it leads.
    pub fn tempo_source(&self, beat: f32) -> Option<usize> {
        let next = self.tempo.partition_point(|t| t.beat <= beat);
        if self.tempo.get(next).is_some_and(|t| t.ramp) {
            Some(next)
        } else {
            next.checked_sub(1)
        }
    }
    pub fn tempo_mut(&mut self, source: Option<usize>) -> &mut f32 {
        match source {
            Some(i) if i < self.tempo.len() => &mut self.tempo[i].bpm,
            _ => &mut self.bpm,
        }
    }
    pub fn key_at(&self, beat: f32) -> &str {
        self.keys
            .iter()
            .take_while(|k| k.beat <= beat)
            .last()
            .map_or(&self.key, |k| &k.key)
    }
    pub(super) fn validate_time(&self) -> Result<()> {
        ensure!(
            self.tempo.len() <= MAX_TEMPO_CHANGES
                && self.tempo.windows(2).all(|w| w[0].beat < w[1].beat)
                && self
                    .tempo
                    .iter()
                    .all(|t| (0.0..=MAX_BEATS).contains(&t.beat) && BPM.contains(&t.bpm)),
            "Invalid tempo changes"
        );
        ensure!(
            self.keys.len() <= 256
                && self.keys.windows(2).all(|w| w[0].beat < w[1].beat)
                && self
                    .keys
                    .iter()
                    .all(|k| (0.0..=MAX_BEATS).contains(&k.beat) && k.key.len() <= 64),
            "Invalid key changes"
        );
        Ok(())
    }
}

#[test]
fn clock_round_trips_jumps_and_ramps() {
    let at = |beat, bpm, ramp| TempoChange { beat, bpm, ramp };
    let c = Clock::new(120., &[at(4., 60., false), at(8., 120., true)]);
    assert!((c.seconds(4.) - 2.).abs() < 1e-9);
    // ln(2) of a one-minute ramp of 15 BPM per beat.
    assert!((c.seconds(8.) - 2. - 4. * 2f64.ln()).abs() < 1e-9);
    assert!((c.bpm_at(6.) - 90.).abs() < 1e-9);
    for i in 0..200 {
        let b = i as f64 / 10.;
        assert!((c.beat(c.seconds(b)) - b).abs() < 1e-6, "{b}");
    }
    assert!(Clock::new(90., &[]).constant());
}

#[test]
fn tempo_edits_reach_the_point_in_force() {
    let mut p = Project {
        bpm: 120.,
        ..Project::default()
    };
    let at = |beat, bpm, ramp| TempoChange { beat, bpm, ramp };
    p.tempo = vec![at(32., 90., false), at(48., 140., true)].into();
    assert_eq!(p.tempo_source(0.), None);
    assert_eq!(p.tempo_source(31.9), None);
    // From beat 32 the song is already on its way to 140.
    assert_eq!(p.tempo_source(32.), Some(1));
    assert_eq!(p.tempo_source(60.), Some(1));
    p.tempo[1].ramp = false;
    assert_eq!(p.tempo_source(40.), Some(0));
    *p.tempo_mut(Some(0)) = 100.;
    assert_eq!((p.bpm, p.tempo[0].bpm, p.tempo[1].bpm), (120., 100., 140.));
}
