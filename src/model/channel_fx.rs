//! The built-in channel strip. The same chain runs on tracks, buses and the
//! master: phase, high-pass, EQ, gate, compressor, then the original low-pass,
//! drive and echo/space, then width and limiter.
use super::*;

pub const MAX_BANDS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
    Notch,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    #[serde(default)]
    pub kind: BandKind,
    pub freq: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default = "default_q")]
    pub q: f32,
}
fn default_q() -> f32 {
    0.71
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Compressor {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
    /// 0 dry, 1 fully compressed.
    pub mix: f32,
}
impl Default for Compressor {
    fn default() -> Self {
        Self {
            threshold_db: -18.,
            ratio: 3.,
            attack_ms: 10.,
            release_ms: 120.,
            knee_db: 6.,
            makeup_db: 0.,
            mix: 1.,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gate {
    pub threshold_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
    /// Gain while closed.
    pub floor_db: f32,
}
impl Default for Gate {
    fn default() -> Self {
        Self {
            threshold_db: -45.,
            attack_ms: 1.,
            hold_ms: 40.,
            release_ms: 120.,
            floor_db: -60.,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Echo {
    /// Delay time in quarter notes.
    pub beats: f32,
    pub feedback: f32,
    pub ping_pong: bool,
    pub low_cut: f32,
    pub high_cut: f32,
}
impl Default for Echo {
    fn default() -> Self {
        Self {
            beats: 0.75,
            feedback: 0.42,
            ping_pong: true,
            low_cut: 20.,
            high_cut: 20_000.,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Reverb {
    /// Seconds to fall by 60 dB.
    pub decay: f32,
    pub predelay_ms: f32,
    /// 0 closet, 1 hall.
    pub size: f32,
    pub damping: f32,
    pub low_cut: f32,
}
impl Default for Reverb {
    fn default() -> Self {
        Self {
            decay: 1.8,
            predelay_ms: 12.,
            size: 0.5,
            damping: 0.5,
            low_cut: 120.,
        }
    }
}

/// Absent sections cost nothing. With `echo` and `reverb` absent the original
/// fixed delay and ambience play, so older songs sound the same. The `delay`
/// and `space` amounts on the track stay the wet levels either way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChannelFx {
    pub high_pass: Option<f32>,
    pub eq: Vec<Band>,
    pub gate: Option<Gate>,
    pub compressor: Option<Compressor>,
    pub echo: Option<Echo>,
    pub reverb: Option<Reverb>,
    /// 0 mono, 1 unchanged, 2 double side level.
    pub width: f32,
    pub invert_left: bool,
    pub invert_right: bool,
    /// Brickwall ceiling in dBFS.
    pub limiter_db: Option<f32>,
}
impl Default for ChannelFx {
    fn default() -> Self {
        Self {
            high_pass: None,
            eq: vec![],
            gate: None,
            compressor: None,
            echo: None,
            reverb: None,
            width: 1.,
            invert_left: false,
            invert_right: false,
            limiter_db: None,
        }
    }
}
impl ChannelFx {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn validate(&self) -> Result<()> {
        let hz = |f: f32| (20.0..=20_000.).contains(&f);
        let level = |f: f32| (-80.0..=0.).contains(&f);
        ensure!(
            self.high_pass.is_none_or(hz)
                && self.eq.len() <= MAX_BANDS
                && self.eq.iter().all(|b| hz(b.freq)
                    && (-24.0..=24.).contains(&b.gain_db)
                    && (0.1..=18.).contains(&b.q)),
            "EQ needs up to 8 bands at 20 to 20000 Hz, -24 to 24 dB and Q 0.1 to 18"
        );
        ensure!(
            self.compressor.is_none_or(|c| level(c.threshold_db)
                && (1.0..=50.).contains(&c.ratio)
                && (0.05..=500.).contains(&c.attack_ms)
                && (1.0..=5000.).contains(&c.release_ms)
                && (0.0..=24.).contains(&c.knee_db)
                && (-24.0..=24.).contains(&c.makeup_db)
                && (0.0..=1.).contains(&c.mix)),
            "Invalid compressor setting"
        );
        ensure!(
            self.gate.is_none_or(|g| level(g.threshold_db)
                && (0.05..=500.).contains(&g.attack_ms)
                && (0.0..=2000.).contains(&g.hold_ms)
                && (1.0..=5000.).contains(&g.release_ms)
                && level(g.floor_db)),
            "Invalid gate setting"
        );
        ensure!(
            self.echo.is_none_or(|e| (0.03125..=8.).contains(&e.beats)
                && (0.0..=0.95).contains(&e.feedback)
                && hz(e.low_cut)
                && hz(e.high_cut)),
            "Invalid delay setting"
        );
        ensure!(
            self.reverb.is_none_or(|r| (0.1..=20.).contains(&r.decay)
                && (0.0..=250.).contains(&r.predelay_ms)
                && (0.0..=1.).contains(&r.size)
                && (0.0..=1.).contains(&r.damping)
                && hz(r.low_cut)),
            "Invalid reverb setting"
        );
        ensure!(
            (0.0..=2.).contains(&self.width)
                && self.limiter_db.is_none_or(|c| (-24.0..=0.).contains(&c)),
            "Width must be 0 to 2 and the limiter ceiling -24 to 0 dB"
        );
        Ok(())
    }
}
