//! Evaluate the musical curves at knots and short control intervals. Ramp the
//! resulting stereo gains and filter/effect coefficients on every audio sample.
//! No per-sample dB conversion, trigonometry, project lookup or heap activity.
use super::*;

pub(super) type Levels = (Frame, [f32; 4]);

pub(super) fn levels(values: [f32; 6], rate: u32, audible: bool) -> Levels {
    let [volume, pan, cutoff, drive, delay, space] = values;
    let angle = (1. + pan) * FRAC_PI_4;
    let g = if audible { db(volume) } else { 0. };
    let alpha = 1. - (-TAU * cutoff / rate as f32).exp();
    (
        [g * angle.cos(), g * angle.sin()],
        [alpha, drive, delay, space],
    )
}

pub(super) struct Motion {
    pub(super) lanes: Automation,
    base: [f32; 6],
    pub(super) clock: Clock,
    pub(super) next: u64,
}

impl Motion {
    pub(super) fn prepare(
        t: &Track,
        base: [f32; 6],
        clock: Clock,
        audible: bool,
    ) -> Option<Box<Self>> {
        (audible && t.automation.active().next().is_some()).then(|| {
            Box::new(Self {
                lanes: t.automation.clone(),
                base,
                clock,
                next: 0,
            })
        })
    }

    fn at(&self, frame: u64, rate: u32) -> Levels {
        let mut values = self.base;
        let beat = (self.clock.beat(frame as f64 / rate as f64)) as f32;
        for lane in self.lanes.active() {
            if let Some(i) = lane.target.basic() {
                values[i] = lane.at(beat);
            }
        }
        levels(values, rate, true)
    }

    pub(super) fn locate(&mut self, frame: u64, rate: u32) -> Levels {
        self.next = frame + 1;
        self.at(frame, rate)
    }

    pub(super) fn live_target(&mut self, frame: u64, rate: u32) -> Levels {
        // During a pointer drag, crossfade into the moving curve over the
        // normal 4 ms mixer ramp. Land where it will be when the ramp ends.
        self.next = frame + (rate / 250).max(1) as u64;
        self.at(self.next - 1, rate)
    }

    pub(super) fn advance(&mut self, f: u64, rate: u32, gain: &mut Gain<2>, fx: &mut Gain<4>) {
        let mut end = u64::MAX;
        for lane in self.lanes.active() {
            let frame = |p: &AutomationPoint| {
                (self.clock.seconds(p.beat as f64) * rate as f64).round() as u64
            };
            let i = lane.points.partition_point(|p| frame(p) < f);
            if let Some(knot) = lane.points.get(i) {
                end = end.min(frame(knot));
                if i > 0 {
                    end = end.min(f + 31);
                }
            }
        }
        // After the final knot leave the controls alone until a seek, loop or edit.
        self.next = end.saturating_add(1);
        let (target, effects) = self.at(if end == u64::MAX { f } else { end }, rate);
        let count = if end == u64::MAX {
            1
        } else {
            (end - f + 1).min(u32::MAX as u64) as u32
        };
        gain.ramp(target, count);
        fx.ramp(effects, count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AutomationTarget::*;

    fn music() -> Project {
        let mut track = Track::new("Sub", Sound::Bass);
        let mut clip = Clip::new("Hold", 0., 4.);
        clip.add(45, 0., 4., 0.75);
        track.clips.push(clip);
        Project {
            bpm: 120.,
            tracks: vec![track],
            ..Default::default()
        }
    }

    fn write(song: &mut Project, target: AutomationTarget, points: &[(f32, f32)]) {
        song.tracks[0].automation.lane_mut(target).points = points
            .iter()
            .map(|&(beat, value)| AutomationPoint::new(beat, value))
            .collect::<Vec<_>>()
            .into();
        song.validate().unwrap();
    }

    #[test]
    fn automation_survives_save_and_controls_the_exported_stereo_mix() {
        let mut song = music();
        write(&mut song, Pan, &[(0., -1.), (1., -1.), (2., 1.)]);
        write(&mut song, Volume, &[(0., -3.), (2.5, -3.), (3., -60.)]);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motion.vibe");
        files::save(&song, &path).unwrap();
        let (reloaded, _) = files::load(&path).unwrap();
        assert_eq!(reloaded, song);
        let path = folder.path().join("motion.wav");
        export(&reloaded, &path).unwrap();
        let mut wav = hound::WavReader::open(&path).unwrap();
        let mut live = Renderer::new(&song, 48_000, true);
        let mut samples = wav.samples::<i16>();
        let mut peak = [[0i32; 2]; 8];
        for row in &mut peak {
            for _ in 0..12_000 {
                let frame = live.next().unwrap();
                for k in 0..2 {
                    let value = samples.next().unwrap().unwrap();
                    assert_eq!(value, (frame[k] * 32767.).round() as i16);
                    row[k] = row[k].max((value as i32).abs());
                }
            }
        }
        assert!(samples.next().is_none());
        assert!(peak[0][0] > 1000 && peak[0][1] == 0);
        assert!(peak[4][0] == 0 && peak[4][1] > 1000);
        assert_eq!(peak[6], [0; 2]);
    }

    #[test]
    fn automation_seeks_loops_and_live_edits_preserve_the_beat() {
        let mut song = music();
        song.repeat = true;
        song.loop_start = 1.;
        song.loop_end = 1.25;
        write(&mut song, Volume, &[(0., -18.), (2., -6.)]);
        write(&mut song, Pan, &[(0., -1.), (2., 1.)]);
        write(&mut song, Cutoff, &[(0., 160.), (2., 4000.)]);
        write(&mut song, Drive, &[(0., 0.), (2., 0.6)]);
        write(&mut song, Delay, &[(0., 0.), (2., 0.8)]);
        write(&mut song, Space, &[(0., 0.), (2., 0.4)]);
        let mut r = Renderer::new(&song, 48_000, true);
        assert_eq!(r.end, 4 * 24_000 + 96_000);
        let (gain, fx) = levels([-12., 0., 800., 0.3, 0.4, 0.2], 48_000, true);
        r.seek(1.);
        assert_eq!(r.tracks[0].1.gain.now, gain);
        assert_eq!(r.tracks[0].1.fx.now, fx);
        assert!(!r.tracks[0].1.buffer.is_empty());
        for _ in 0..=6000 {
            r.next().unwrap();
        }
        assert_eq!(r.tracks[0].1.gain.now, gain);
        assert_eq!(r.tracks[0].1.fx.now, fx);
        let mut changed = song.clone();
        changed.bpm = 60.;
        write(&mut changed, Volume, &[(0., -60.)]);
        r.refresh(&song, &changed);
        assert_eq!(r.position, 48_002);
        r.next().unwrap();
        assert!(r.tracks[0].1.gain.now[0] > 0.);
        for _ in 1..192 {
            r.next().unwrap();
        }
        assert_eq!(r.tracks[0].1.gain.now, [0., 0.]);
        let mut bypass = changed.clone();
        bypass.tracks[0].automation.lane_mut(Volume).bypass = true;
        r.refresh(&changed, &bypass);
        for _ in 0..192 {
            r.next().unwrap();
        }
        assert!(r.tracks[0].1.gain.now[0] > gain[0]);
        let mut muted = bypass.clone();
        muted.tracks[0].mute = true;
        r.refresh(&bypass, &muted);
        for _ in 0..192 {
            r.next().unwrap();
        }
        assert_eq!(r.next(), Some([0., 0.]));
    }
}
