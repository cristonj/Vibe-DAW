//! Track envelopes use absolute quarter-note positions and the mixer's native
//! units. This keeps them independent of clip moves, meter and sample rate.
use super::{MAX_BEATS, SharedList, Track};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const MAX_LANE_POINTS: usize = 4096;

/// A mixer control whose range determines the units of its envelope.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationTarget {
    #[default]
    Volume,
    Pan,
    Cutoff,
    Drive,
    Delay,
    Space,
}

impl AutomationTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Volume => "Volume",
            Self::Pan => "Pan",
            Self::Cutoff => "Low pass",
            Self::Drive => "Drive",
            Self::Delay => "Echo",
            Self::Space => "Space",
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Volume,
        Self::Pan,
        Self::Cutoff,
        Self::Drive,
        Self::Delay,
        Self::Space,
    ];

    pub fn base(self, track: &Track) -> f32 {
        match self {
            Self::Volume => track.volume_db,
            Self::Pan => track.pan,
            Self::Cutoff => track.cutoff,
            Self::Drive => track.drive,
            Self::Delay => track.delay,
            Self::Space => track.space,
        }
    }

    pub fn range(self) -> std::ops::RangeInclusive<f32> {
        match self {
            Self::Volume => -60.0..=12.,
            Self::Pan => -1.0..=1.,
            Self::Cutoff => 40.0..=20_000.,
            _ => 0.0..=1.,
        }
    }

    // Match the logarithmic filter knob. A straight line on the envelope
    // sweeps through equal octaves in equal time.
    pub fn normalize(self, value: f32) -> f32 {
        match self {
            Self::Volume => (value + 60.) / 72.,
            Self::Pan => (value + 1.) * 0.5,
            Self::Cutoff => (value / 40.).ln() / 500f32.ln(),
            _ => value,
        }
    }

    pub fn value(self, fraction: f32) -> f32 {
        let t = fraction.clamp(0., 1.);
        match self {
            Self::Volume => t * 72. - 60.,
            Self::Pan => t * 2. - 1.,
            Self::Cutoff => (40. * 500f32.powf(t)).min(20_000.),
            _ => t,
        }
    }
}

/// A control value at an absolute quarter-note position.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationPoint {
    pub beat: f32,
    pub value: f32,
}

/// Ordered points for one control. Bypassing keeps the points intact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationLane {
    #[serde(default)]
    pub id: super::ObjectId,
    pub target: AutomationTarget,
    #[serde(default)]
    pub bypass: bool,
    pub points: SharedList<AutomationPoint>,
}

impl AutomationLane {
    /// Hold either endpoint outside the written interval.
    pub fn at(&self, beat: f32) -> f32 {
        let i = self.points.partition_point(|p| p.beat <= beat);
        if i == 0 {
            return self.points[0].value;
        }
        let left = self.points[i - 1];
        let Some(right) = self.points.get(i) else {
            return left.value;
        };
        let t = (beat - left.beat) / (right.beat - left.beat);
        if self.target == AutomationTarget::Cutoff {
            left.value * (right.value / left.value).powf(t)
        } else {
            left.value + t * (right.value - left.value)
        }
    }
}

/// Track envelopes indexed by target, with at most one lane per control.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Automation(pub(super) SharedList<AutomationLane>);

impl Automation {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn end(&self) -> f32 {
        self.0
            .iter()
            .filter_map(|lane| lane.points.last())
            .map(|p| p.beat)
            .fold(0., f32::max)
    }

    pub fn active(&self) -> impl Iterator<Item = &AutomationLane> {
        self.0
            .iter()
            .filter(|lane| !lane.bypass && !lane.points.is_empty())
    }

    pub fn lane(&self, target: AutomationTarget) -> Option<&AutomationLane> {
        self.0.iter().find(|lane| lane.target == target)
    }

    pub fn read(&self, target: AutomationTarget, beat: f32) -> Option<f32> {
        self.active()
            .find(|lane| lane.target == target)
            .map(|lane| lane.at(beat))
    }

    pub fn lane_mut(&mut self, target: AutomationTarget) -> &mut AutomationLane {
        let i = self
            .0
            .iter()
            .position(|lane| lane.target == target)
            .unwrap_or_else(|| {
                self.0.push(AutomationLane {
                    id: super::ObjectId::new(),
                    target,
                    bypass: false,
                    points: SharedList::default(),
                });
                self.0.len() - 1
            });
        &mut self.0[i]
    }

    pub fn clear(&mut self, target: AutomationTarget) {
        self.0.retain(|lane| lane.target != target);
    }

    pub fn validate(&self) -> Result<()> {
        let mut seen = [false; AutomationTarget::ALL.len()];
        for lane in &self.0 {
            let key = lane.target as usize;
            ensure!(!seen[key], "Duplicate automation lane");
            seen[key] = true;
            ensure!(
                (1..=MAX_LANE_POINTS).contains(&lane.points.len()),
                "Invalid automation point count"
            );
            let mut previous = -1.;
            for point in &lane.points {
                ensure!(
                    point.beat > previous
                        && (0.0..=MAX_BEATS).contains(&point.beat)
                        && lane.target.range().contains(&point.value),
                    "Invalid automation time, order or value"
                );
                previous = point.beat;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AutomationTarget::*;

    #[test]
    fn automation_interpolates_in_mixer_units_and_holds_endpoints() {
        let mut a = Automation::default();
        for (target, start, expected, end) in [
            (Volume, -24., -12., 0.),
            (Pan, 1., 0., -1.),
            (Cutoff, 80., 800., 8000.),
            (Drive, 0., 0.375, 0.75),
            (Delay, 0., 0.25, 0.5),
            (Space, 1., 0.5, 0.),
        ] {
            a.lane_mut(target).points = vec![
                AutomationPoint {
                    beat: 1.,
                    value: start,
                },
                AutomationPoint {
                    beat: 3.,
                    value: end,
                },
            ]
            .into();
            assert_eq!(a.read(target, 0.), Some(start));
            assert_eq!(a.read(target, 2.), Some(expected));
            assert_eq!(a.read(target, 4.), Some(end));
        }
        a.validate().unwrap();
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Automation>(&json).unwrap(), a);
        let original = a.clone();
        a.lane_mut(Pan).bypass = true;
        assert_eq!(a.read(Pan, 1.), None);
        assert_eq!(original.read(Pan, 1.), Some(1.));
        a.clear(Pan);
        assert!(a.lane(Pan).is_none());
    }

    #[test]
    fn automation_rejects_invalid_points_and_duplicate_targets() {
        for json in [
            r#"[{"target":"volume","points":[]}]"#,
            r#"[{"target":"delay","points":[{"beat":1,"value":2}]}]"#,
            r#"[{"target":"pan","points":[{"beat":0,"value":1},{"beat":0,"value":0}]}]"#,
            r#"[{"target":"volume","points":[{"beat":-1,"value":0}]}]"#,
            r#"[{"target":"pan","points":[{"beat":1,"value":0}]},{"target":"pan","points":[{"beat":0,"value":1}]}]"#,
        ] {
            assert!(
                serde_json::from_str::<Automation>(json)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }
}
