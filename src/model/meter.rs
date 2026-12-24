//! Musical positions use one-based bars and denominator beats. All event
//! times, including the audio clock and MIDI positions, stay in quarter notes.
use super::{MAX_BEATS, Project, SharedList};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

/// A bar contains numerator beats, each spanning 4 / denominator quarter notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub numerator: u8,
    pub denominator: u8,
}

impl Signature {
    pub const fn new(numerator: u8, denominator: u8) -> Self {
        Self {
            numerator,
            denominator,
        }
    }
    pub fn unit(self) -> f32 {
        4. / self.denominator as f32
    }
    pub fn length(self) -> f32 {
        self.unit() * self.numerator as f32
    }
    fn validate(self) -> Result<()> {
        ensure!(
            (1..=32).contains(&self.numerator) && matches!(self.denominator, 1 | 2 | 4 | 8 | 16),
            "Unsupported time signature {self}. Use 1–32 beats of length 1, 2, 4, 8 or 16."
        );
        Ok(())
    }
}

impl std::fmt::Display for Signature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
    }
}

/// A signature starting at a one-based bar and its absolute quarter-note position.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeterChange {
    pub bar: u32,
    pub start: f32,
    #[serde(flatten)]
    pub signature: Signature,
}

impl MeterChange {
    fn at_bar(self, bar: u32) -> f32 {
        self.start + bar.saturating_sub(self.bar) as f32 * self.signature.length()
    }
}

/// Each marker indexes a region by both bar and absolute quarter note. The
/// second index keeps playhead lookups logarithmic even in a long score.
/// All supported beat lengths are exact multiples of 1/4 quarter note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MeterMap(SharedList<MeterChange>);

impl Default for MeterMap {
    fn default() -> Self {
        Self(
            vec![MeterChange {
                bar: 1,
                start: 0.,
                signature: Signature::new(4, 4),
            }]
            .into(),
        )
    }
}

impl MeterMap {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.0.first().is_some_and(|m| m.bar == 1 && m.start == 0.),
            "The first time signature must start at bar 1"
        );
        for (i, change) in self.0.iter().enumerate() {
            change.signature.validate()?;
            ensure!(
                change.start < MAX_BEATS,
                "Time signature beyond the end of the timeline"
            );
            if i > 0 {
                let last = self.0[i - 1];
                ensure!(
                    change.bar > last.bar && change.start == last.at_bar(change.bar),
                    "Time signatures must start at successive bar boundaries"
                );
            }
        }
        Ok(())
    }
    pub fn changes(&self) -> &[MeterChange] {
        &self.0
    }
    fn by_bar(&self, bar: u32) -> MeterChange {
        self.0[self.0.partition_point(|m| m.bar <= bar.max(1)) - 1]
    }
    fn by_beat(&self, quarter: f32) -> MeterChange {
        self.0[self.0.partition_point(|m| m.start <= quarter.max(0.)) - 1]
    }
    pub fn signature_at(&self, quarter: f32) -> Signature {
        self.by_beat(quarter).signature
    }
    pub fn bar_at(&self, quarter: f32) -> u32 {
        let active = self.by_beat(quarter);
        let offset = (quarter.min(MAX_BEATS) - active.start) / active.signature.length();
        active.bar + offset as u32
    }
    pub fn bar_start(&self, bar: u32) -> f32 {
        self.by_bar(bar).at_bar(bar)
    }
    /// The last bar touched by a half-open range ending here.
    pub fn bar_before(&self, end: f32) -> u32 {
        let bar = self.bar_at(end);
        if bar > 1 && end == self.bar_start(bar) {
            bar - 1
        } else {
            bar
        }
    }
    pub fn bar_end(&self, bar: u32) -> f32 {
        self.bar_start(bar + 1).min(MAX_BEATS)
    }
    pub fn bars_between(&self, start: f32, end: f32) -> f32 {
        let fraction = |q| {
            let bar = self.bar_at(q);
            (
                bar,
                (q - self.bar_start(bar)) / self.signature_at(q).length(),
            )
        };
        let (a, before) = fraction(start);
        let (b, after) = fraction(end);
        (b - a) as f32 + after - before
    }
    /// Bar, beat, sixteenth within the beat. In 7/8 that last digit is 1 or 2.
    pub fn parts(&self, quarter: f32) -> (u32, u32, u32) {
        let bar = self.bar_at(quarter);
        let in_bar = quarter - self.bar_start(bar);
        let unit = self.signature_at(quarter).unit();
        (
            bar,
            (in_bar / unit) as u32 + 1,
            (in_bar % unit * 4.) as u32 + 1,
        )
    }
    pub fn position(&self, quarter: f32) -> String {
        let (bar, beat, sub) = self.parts(quarter);
        format!("{bar:03}.{beat}.{sub}")
    }
    /// The same without padding, for text that does not have to hold still.
    pub fn place(&self, quarter: f32) -> String {
        let (bar, beat, sub) = self.parts(quarter);
        format!("{bar}.{beat}.{sub}")
    }
    /// Reads "9", "9.2" or "9.2.3": bar, beat and sixteenth, counted from 1.
    pub fn read_place(&self, text: &str) -> Option<f32> {
        let mut parts = text.trim().split(['.', ':', ' ']);
        let mut next = || match parts.next() {
            Some(part) => part.parse::<u32>().ok().filter(|&n| n > 0),
            None => Some(1),
        };
        let (bar, beat, sub) = (next()?, next()?, next()?);
        let start = self.bar_start(bar);
        let signature = self.signature_at(start);
        let unit = signature.unit();
        if beat > signature.numerator as u32 || (sub - 1) as f32 * 0.25 >= unit {
            return None;
        }
        let at = start + (beat - 1) as f32 * unit + (sub - 1) as f32 * 0.25;
        (parts.next().is_none() && at <= MAX_BEATS).then_some(at)
    }

    /// Keeps every change that starts a bar. Returns the bar and name of each
    /// one that cannot be used, without moving the others.
    pub fn from_starts_lossy(
        changes: impl IntoIterator<Item = (f32, Option<Signature>, String)>,
    ) -> (Self, Vec<(u32, String)>) {
        let mut map = Self::default();
        let mut skipped = vec![];
        for (start, signature, name) in changes {
            let bar = map.bar_at(start);
            match signature.filter(|s| s.validate().is_ok()) {
                Some(signature) if start == 0. => map.0[0].signature = signature,
                Some(signature) if start < MAX_BEATS && map.bar_start(bar) == start => {
                    map.0.push(MeterChange {
                        bar,
                        start,
                        signature,
                    })
                }
                _ => skipped.push((bar, name)),
            }
        }
        (map, skipped)
    }

    // MIDI uses absolute ticks. Reject an unrepresentable change rather than
    // rounding it to another bar and shifting the rest of the score.
    pub fn from_starts(changes: impl IntoIterator<Item = (f32, Signature)>) -> Result<Self> {
        let mut map = Self::default();
        for (start, signature) in changes {
            signature.validate()?;
            ensure!(
                (0.0..MAX_BEATS).contains(&start),
                "Time signature outside the timeline"
            );
            if start == 0. {
                map.0[0].signature = signature;
                continue;
            }
            let bar = map.bar_at(start);
            ensure!(
                map.bar_start(bar) == start,
                "MIDI time signature change at quarter {start} falls inside a bar"
            );
            map.0.push(MeterChange {
                bar,
                start,
                signature,
            });
        }
        map.validate()?;
        Ok(map)
    }
}

impl Project {
    /// Meter changes reflow later bar markers and a bar-aligned loop, never
    /// existing music or cues. A failed edit leaves the original map intact.
    pub fn set_meter(&mut self, bar: u32, signature: Option<Signature>) -> Result<()> {
        ensure!(
            (1..=self.meter.bar_before(MAX_BEATS)).contains(&bar),
            "Bar outside the timeline"
        );
        let mut next = self.meter.clone();
        let index = next.0.partition_point(|m| m.bar < bar);
        let exists = next.0.get(index).is_some_and(|m| m.bar == bar);
        if let Some(signature) = signature {
            signature.validate()?;
            if exists {
                next.0[index].signature = signature;
            } else {
                let start = next.bar_start(bar);
                next.0.insert(
                    index,
                    MeterChange {
                        bar,
                        start,
                        signature,
                    },
                );
            }
        } else {
            ensure!(
                bar > 1 && exists,
                "Choose a time signature change after bar 1"
            );
            next.0.remove(index);
        }
        for i in index.max(1)..next.0.len() {
            let start = next.0[i - 1].at_bar(next.0[i].bar);
            next.0[i].start = start;
        }
        next.validate()?;
        let first = self.meter.bar_at(self.loop_start);
        let last = self.meter.bar_before(self.loop_end);
        if self.loop_start == self.meter.bar_start(first)
            && self.loop_end == self.meter.bar_end(last)
        {
            self.loop_start = next.bar_start(first.min(next.bar_before(MAX_BEATS)));
            self.loop_end = next.bar_end(last);
        }
        self.meter = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_changes_round_trip_and_reflow_bars_without_moving_music() -> Result<()> {
        let mut p = Project::demo();
        let source = p.clone();
        p.loop_end = 16.;
        p.set_meter(1, Some(Signature::new(3, 4)))?;
        p.set_meter(2, Some(Signature::new(7, 8)))?;
        p.set_meter(4, Some(Signature::new(5, 4)))?;
        p.validate()?;
        assert_eq!(p.loop_end, 15.);
        assert_eq!(p.meter.position(6.25), "002.7.2");
        assert_eq!(p.meter.position(6.5), "003.1.1");
        for (text, beat) in [
            ("1", 0.),
            ("2", 3.),
            ("2.7.2", 6.25),
            ("003.1.1", 6.5),
            (" 2.2 ", 3.5),
        ] {
            assert_eq!(p.meter.read_place(text), Some(beat), "{text}");
        }
        assert_eq!(p.meter.place(6.25), "2.7.2");
        for text in ["", "0", "2.8", "2.7.3", "2.1.1.1", "x"] {
            assert_eq!(p.meter.read_place(text), None, "{text}");
        }
        assert_eq!(p.meter.bar_before(6.5), 2);
        assert_eq!(p.meter.bar_start(4), 10.);
        assert_eq!(p.meter.bars_between(3., 12.5), 2.5);
        let json = serde_json::to_string(&p)?;
        let loaded: Project = serde_json::from_str(&json)?;
        loaded.validate()?;
        assert_eq!(loaded, p);
        p.set_meter(1, Some(Signature::new(2, 4)))?;
        assert_eq!(p.meter.bar_start(4), 9.);
        p.set_meter(2, None)?;
        assert_eq!(p.meter.bar_start(4), 6.);
        assert_eq!(p.loop_end, 11.);
        assert_eq!(p.tracks, source.tracks);
        assert_eq!(p.cues, source.cues);
        let mut old = serde_json::to_value(&p)?;
        old.as_object_mut().unwrap().remove("meter");
        assert_eq!(
            serde_json::from_value::<Project>(old)?.meter,
            MeterMap::default()
        );
        Ok(())
    }

    #[test]
    fn meter_extremes_and_failed_edits_are_safe() -> Result<()> {
        let mut p = Project::default();
        p.set_meter(1, Some(Signature::new(1, 16)))?;
        let last = p.meter.bar_before(MAX_BEATS);
        assert_eq!(last, 16_384);
        p.set_meter(last, Some(Signature::new(32, 1)))?;
        assert_eq!(p.meter.bar_end(last), MAX_BEATS);
        let original = p.clone();
        for (bar, sig) in [
            (1, None),
            (1, Some(Signature::new(4, 4))),
            (0, Some(Signature::new(3, 4))),
            (5, Some(Signature::new(0, 4))),
            (4, Some(Signature::new(3, 0))),
            (2, Some(Signature::new(8, 3))),
        ] {
            assert!(p.set_meter(bar, sig).is_err());
            assert_eq!(p, original);
        }
        p.meter.0[1].start = 1.;
        assert!(p.validate().is_err());
        p.meter.0.clear();
        assert!(p.validate().is_err());
        Ok(())
    }
}
