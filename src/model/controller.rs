//! Links from the knobs and faders of a plugged-in controller to the mixer.
use super::*;

pub const MAX_LINKS: usize = 256;

/// One MIDI control change moves one mixer control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControllerLink {
    /// MIDI channel, counted from zero.
    pub channel: u8,
    pub number: u8,
    /// The track it moves. None for the master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<HexId>,
    pub target: AutomationTarget,
}
impl ControllerLink {
    pub(super) fn valid(&self) -> bool {
        self.channel < 16 && self.number < 128
    }
    /// What the control is set to when the controller sends `data`.
    pub fn value(&self, data: u8) -> f32 {
        let x = f32::from(data.min(127)) / 127.;
        if self.target == AutomationTarget::Volume {
            // The same travel as the fader on screen.
            (12. - 72. * (1. - x).powf(1.6)).clamp(-60., 12.)
        } else {
            self.target.value(x)
        }
    }
}

impl AutomationTarget {
    /// Move the mixer control itself. False when the track has nothing to move,
    /// such as the threshold of a compressor that is off.
    pub fn set(self, track: &mut Track, value: f32) -> bool {
        let (low, high) = self.range().into_inner();
        let value = value.clamp(low, high);
        let place = match self {
            Self::Volume => &mut track.volume_db,
            Self::Pan => &mut track.pan,
            Self::Cutoff => &mut track.cutoff,
            Self::Drive => &mut track.drive,
            Self::Delay => &mut track.delay,
            Self::Space => &mut track.space,
            Self::HighPass => track.fx.high_pass.get_or_insert(low),
            Self::Width => &mut track.fx.width,
            Self::SendA => &mut track.routing.sends[0].1,
            Self::SendB => &mut track.routing.sends[1].1,
            Self::Send(i) => match track.routing.sends.get_mut(i as usize) {
                Some(send) => &mut send.1,
                None => return false,
            },
            Self::EchoFeedback => match &mut track.fx.echo {
                Some(echo) => &mut echo.feedback,
                None => return false,
            },
            Self::ReverbDecay => match &mut track.fx.reverb {
                Some(reverb) => &mut reverb.decay,
                None => return false,
            },
            Self::CompThreshold => match &mut track.fx.compressor {
                Some(compressor) => &mut compressor.threshold_db,
                None => return false,
            },
            Self::EqGain(i) => match track.fx.eq.get_mut(i as usize) {
                Some(band) => &mut band.gain_db,
                None => return false,
            },
            Self::Plugin(slot, id) => {
                let Some(slot) = track.inserts.iter_mut().find(|s| s.id.0 == slot.0) else {
                    return false;
                };
                slot.set(id, f64::from(value));
                return true;
            }
        };
        *place = value;
        true
    }

    /// Every control this track has that a lane can follow.
    pub fn all(track: &Track) -> Vec<Self> {
        let mut all: Vec<_> = Self::ALL.into_iter().chain(Self::MORE).collect();
        all.extend((2..SENDS as u8).map(Self::Send));
        let bands = track.fx.eq.iter().enumerate();
        all.extend(
            bands
                .filter(|(_, b)| b.kind.uses_gain())
                .map(|(i, _)| Self::EqGain(i as u8)),
        );
        for slot in &track.inserts {
            all.extend(
                slot.settings
                    .iter()
                    .map(|(id, _)| Self::Plugin(slot.id.into(), *id)),
            );
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_reaches_the_whole_range_of_every_control() {
        let mut t = Track::new("Keys", Sound::Keys);
        t.fx.eq.push(Band {
            kind: BandKind::Peak,
            freq: 400.,
            gain_db: 0.,
            q: 1.,
        });
        t.fx.echo = Some(Default::default());
        t.fx.reverb = Some(Default::default());
        t.fx.compressor = Some(Default::default());
        for target in AutomationTarget::all(&t) {
            let link = ControllerLink {
                channel: 0,
                number: 7,
                track: None,
                target,
            };
            let (low, high) = target.range().into_inner();
            for (data, end) in [(0, low), (127, high)] {
                let v = link.value(data);
                assert!((v - end).abs() < 0.01 * (high - low), "{target:?} {v}");
                assert!(target.set(&mut t, v), "{target:?}");
                assert_eq!(target.base(&t), v, "{target:?}");
            }
        }
        t.fx.compressor = None;
        assert!(!AutomationTarget::CompThreshold.set(&mut t, -10.));
        assert!(t.fx.compressor.is_none());
    }
}
