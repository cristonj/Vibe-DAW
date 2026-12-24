//! The grid that notes, clips and points snap to.

use crate::model::{MAX_BEATS, MeterMap};
use eframe::egui::Context;

/// How far apart grid lines are. Saved as a number of beats, with 0 for off
/// and -1 for whole bars.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "f32", into = "f32")]
pub(crate) struct Snap(f32);

impl From<f32> for Snap {
    fn from(v: f32) -> Self {
        match v {
            v if !v.is_finite() => Self(0.25),
            v if v < 0. => Self::BAR,
            0. => Self::OFF,
            v => Self(v.clamp(1. / 64., 16.)),
        }
    }
}
impl From<Snap> for f32 {
    fn from(g: Snap) -> f32 {
        g.0
    }
}

/// Rounding in thirds must not leave a cell this short behind.
const SLIVER: f32 = 1e-4;

impl Snap {
    pub const OFF: Self = Self(0.);
    pub const BAR: Self = Self(-1.);
    pub const SIXTEENTH: Self = Self(0.25);
    pub const ALL: [(Self, &str, &str); 13] = [
        (Self::OFF, "Off", "Off"),
        (Self::BAR, "Bar", "Bar"),
        (Self(2.), "1/2", "1/2"),
        (Self(1.), "1/4", "1/4"),
        (Self(0.5), "1/8", "1/8"),
        (Self(0.25), "1/16", "1/16"),
        (Self(0.125), "1/32", "1/32"),
        (Self(2. / 3.), "1/4T", "1/4 triplet"),
        (Self(1. / 3.), "1/8T", "1/8 triplet"),
        (Self(1. / 6.), "1/16T", "1/16 triplet"),
        (Self(1.5), "1/4.", "1/4 dotted"),
        (Self(0.75), "1/8.", "1/8 dotted"),
        (Self(0.375), "1/16.", "1/16 dotted"),
    ];

    pub fn is(self, other: Self) -> bool {
        (self.0 - other.0).abs() < 1e-3
    }
    /// A short label for a button.
    pub fn label(self) -> String {
        let known = Self::ALL.iter().find(|g| self.is(g.0));
        known.map_or_else(|| format!("{} beats", self.0), |g| g.1.into())
    }
    /// A length as a note value where it has one, or as beats.
    pub fn length_label(beats: f64) -> String {
        let named = Self::ALL[2..].iter();
        let found = named
            .clone()
            .find(|g| (f64::from(g.0.0) - beats).abs() < 1e-3);
        found.map_or_else(
            || {
                let beats = (beats * 1000.).round() / 1000.;
                format!("{beats} beat{}", if beats == 1. { "" } else { "s" })
            },
            |g| g.1.into(),
        )
    }
    /// Reads "1/8", "1/4." or "1/8T", or a number of beats.
    pub fn read_length(text: &str) -> Option<f64> {
        let text = text.trim();
        let named = Self::ALL[2..].iter();
        let found = named.clone().find(|g| g.1.eq_ignore_ascii_case(text));
        if let Some(g) = found {
            return Some(g.0.0.into());
        }
        let text = text.trim_end_matches("beats").trim_end_matches("beat");
        text.trim().parse().ok()
    }
    /// A length in beats, for step rows that cannot do without one.
    pub fn step(self) -> f32 {
        if self.0 > 0. { self.0 } else { 0.25 }
    }
    /// The same, as a grid.
    pub fn stepped(self) -> Self {
        Self(self.step())
    }
    /// How far one press of an arrow key moves.
    pub fn nudge(self, meter: &MeterMap, at: f32) -> f32 {
        match self {
            Self::OFF => 1. / 32.,
            Self::BAR => meter.signature_at(at).length(),
            Self(step) => step,
        }
    }
    /// The grid itself, or no grid while Shift is held.
    pub fn unless_shift(self, ctx: &Context) -> Self {
        if ctx.input(|i| i.modifiers.shift) {
            Self::OFF
        } else {
            self
        }
    }
    /// The cell around a beat. The grid starts again at each downbeat, so a
    /// quarter-note grid in 7/8 has three full cells and an eighth-note cell.
    /// With the grid off a cell has no length.
    pub fn cell(self, meter: &MeterMap, origin: f32, at: f32) -> (f32, f32) {
        let q = at.clamp(origin, MAX_BEATS);
        if self == Self::OFF {
            return (q, q);
        }
        let bar = meter.bar_at(q);
        let start = meter.bar_start(bar).max(origin);
        let end = meter.bar_end(bar);
        if self == Self::BAR {
            return (start, end);
        }
        let last = ((end - start - SLIVER) / self.0).floor().max(0.);
        let left = start + ((q - start + SLIVER) / self.0).floor().min(last) * self.0;
        let right = left + self.0;
        (left, if right > end - SLIVER { end } else { right })
    }
    /// The nearest cell edge, taking the later one on ties.
    pub fn snap(self, meter: &MeterMap, origin: f32, at: f32) -> f32 {
        let (a, b) = self.cell(meter, origin, at);
        if at - a < b - at { a } else { b }
    }
    /// The spacing worth drawing in the bar at this beat.
    pub fn drawn(self, meter: &MeterMap, at: f32, ppb: f32) -> f32 {
        let sig = meter.signature_at(at);
        match self {
            Self::BAR => sig.length(),
            Self(step) if step > 0. && step * ppb >= 4. => step,
            _ if sig.unit() * ppb >= 4. => sig.unit(),
            _ => sig.length(),
        }
    }
    /// Grid lines between two beats.
    pub fn lines(
        self,
        meter: &MeterMap,
        origin: f32,
        range: std::ops::Range<f32>,
        ppb: f32,
    ) -> Vec<f32> {
        let mut lines = vec![];
        for bar in meter.bar_at(range.start.max(origin))..=meter.bar_before(range.end) {
            let start = meter.bar_start(bar);
            let (from, end) = (start.max(origin), meter.bar_end(bar).min(range.end));
            let step = self.drawn(meter, start, ppb);
            let first = ((range.start - from) / step).floor().max(0.) as usize;
            let all = (first..).map(|k| from + k as f32 * step);
            lines.extend(all.take_while(|&q| q < end - SLIVER));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_read_and_show_as_note_values() {
        for (text, beats) in [
            ("1/8", 0.5),
            ("1/4.", 1.5),
            ("1/8t", 1. / 3.),
            ("2.5 beats", 2.5),
        ] {
            assert!((Snap::read_length(text).unwrap() - beats).abs() < 1e-6);
        }
        assert_eq!(Snap::length_label(0.5), "1/8");
        assert_eq!(Snap::length_label(1. / 3.), "1/8T");
        assert_eq!(Snap::length_label(4.), "4 beats");
        assert_eq!(Snap::read_length("long"), None);
    }
    use crate::model::Signature;

    fn mixed() -> MeterMap {
        MeterMap::from_starts([(4., Signature::new(7, 8))]).unwrap()
    }

    #[test]
    fn triplets_fill_each_bar_without_slivers() {
        let meter = mixed();
        for step in [1. / 3., 1. / 6., 2. / 3.] {
            let grid = Snap::from(step);
            let mut at = 0.;
            while at < 14. {
                let (a, b) = grid.cell(&meter, 0., at);
                assert!((a - at).abs() < 1e-3, "{step}: {a} is not {at}");
                assert!(b - a > 0.1, "{step}: {a} to {b}");
                assert_eq!(grid.snap(&meter, 0., a + 0.01), a);
                at = b;
            }
            for bar in 1..4 {
                let start = meter.bar_start(bar);
                assert_eq!(grid.cell(&meter, 0., start).0, start);
            }
        }
    }

    #[test]
    fn bars_follow_the_meter_and_off_changes_nothing() {
        let meter = mixed();
        assert_eq!(Snap::BAR.cell(&meter, 0., 5.), (4., 7.5));
        assert_eq!(Snap::BAR.snap(&meter, 0., 6.9), 7.5);
        assert_eq!(Snap::BAR.nudge(&meter, 5.), 3.5);
        assert_eq!(Snap::OFF.snap(&meter, 0., 5.123), 5.123);
        assert!(Snap::OFF.step() > 0. && Snap::OFF.nudge(&meter, 0.) > 0.);
        for grid in [Snap::OFF, Snap::BAR, Snap::from(1. / 6.)] {
            for ppb in [0.01, 1., 60.] {
                assert!(grid.drawn(&meter, 0., ppb) > 0.);
                let lines = grid.lines(&meter, 0., 0.0..11., ppb);
                assert!(lines.windows(2).all(|w| w[1] - w[0] > 0.1));
                assert!(lines.contains(&4.) && lines.contains(&7.5));
            }
        }
    }

    #[test]
    fn every_choice_has_its_own_label_and_survives_saving() {
        for (i, (grid, short, _)) in Snap::ALL.iter().enumerate() {
            let saved = serde_json::to_string(grid).unwrap();
            let back: Snap = serde_json::from_str(&saved).unwrap();
            assert_eq!(back, *grid);
            assert_eq!(back.label(), *short);
            assert!(Snap::ALL[..i].iter().all(|g| g.1 != *short));
        }
    }
}
