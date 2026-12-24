//! The metronome and the count-in. Clicks join the sound on its way to the
//! speakers, after the mix, its meters and the scope. The renderer never sees
//! them, so exports, freezes and stems cannot contain them.
use super::*;

/// Bars counted before the playhead reaches `start`. The part before bar 1
/// plays as silence with clicks, so nothing in the song has to move.
#[derive(Clone, Copy, Debug)]
pub struct CountIn {
    pub start: f32,
    pub bars: u32,
}
impl CountIn {
    /// The beat of the first click. Negative before bar 1.
    fn first(&self, p: &Project) -> f32 {
        self.start - self.bars as f32 * p.meter.signature_at(self.start).length()
    }
    /// Where the song starts to play, and the seconds until `start` is heard.
    pub fn lead(&self, p: &Project) -> (f32, f64) {
        let first = self.first(p);
        let seconds = p.clock().span(first.into(), self.start.into());
        (first.max(0.), seconds)
    }
}

/// Every click of a song by its frame. Those before bar 1 are negative.
#[derive(Default, Clone, PartialEq, Debug)]
pub(super) struct Plan {
    hits: Vec<(i64, bool)>,
    /// Clicks before this frame belong to the count-in.
    until: i64,
    /// Silent frames before the song.
    pub lead: u64,
}
impl Plan {
    pub fn new(p: &Project, count: Option<CountIn>, rate: u32) -> Self {
        let clock = p.clock();
        let frame = |beat: f32| (clock.seconds(beat.into()) * f64::from(rate)).round() as i64;
        let mut plan = Self::default();
        let mut from = 0.;
        if let Some(count) = count.filter(|c| c.bars > 0) {
            let sig = p.meter.signature_at(count.start);
            let first = count.first(p);
            let beats = u32::from(sig.numerator);
            plan.hits.extend((0..count.bars * beats).map(|i| {
                (
                    frame(first + i as f32 * sig.unit()),
                    i.is_multiple_of(beats),
                )
            }));
            plan.until = frame(count.start);
            plan.lead = (-frame(first)).max(0) as u64;
            from = count.start;
        }
        for bar in p.meter.bar_at(from)..=p.meter.bar_before(MAX_BEATS) {
            let start = p.meter.bar_start(bar);
            let sig = p.meter.signature_at(start);
            for i in 0..sig.numerator {
                let beat = start + f32::from(i) * sig.unit();
                if (from..MAX_BEATS).contains(&beat) {
                    plan.hits.push((frame(beat), i == 0));
                }
            }
        }
        plan
    }
    /// Whether an edit between two songs moves any click.
    pub fn moved(a: &Project, b: &Project) -> bool {
        a.bpm != b.bpm || a.tempo != b.tempo || a.meter != b.meter
    }
}

/// Two short pitched taps. The first beat of a bar is higher and louder.
fn tap(rate: u32, accent: bool) -> Vec<f32> {
    let (hz, peak) = if accent { (1760., 0.5) } else { (1175., 0.34) };
    let rate = rate as f32;
    let length = 0.045;
    (0..(rate * length) as usize)
        .map(|i| {
            let t = i as f32 / rate;
            let ends = (t / 0.0004).min(1.) * ((length - t) / 0.005).min(1.);
            let ring = (TAU * hz * t).sin() + 0.3 * (TAU * hz * 2.7 * t).sin() * (-t / 0.003).exp();
            ring * peak * ends * (-t / 0.009).exp()
        })
        .collect()
}

/// Lives on the render thread and never allocates there.
pub(super) struct Click {
    plan: Plan,
    taps: [Vec<f32>; 2],
    next: usize,
    /// The frame after the last one, to notice jumps and loops.
    expected: i64,
    /// Which tap is sounding, how far it is and how loud.
    ringing: Option<(usize, usize, f32)>,
}
impl Click {
    pub fn new(rate: u32) -> Self {
        Self {
            plan: Plan::default(),
            taps: [false, true].map(|accent| tap(rate, accent)),
            next: 0,
            expected: i64::MIN,
            ringing: None,
        }
    }
    /// Swaps the plans, so the old one is freed elsewhere.
    pub fn install(&mut self, plan: &mut Plan) {
        std::mem::swap(&mut self.plan, plan);
        self.expected = i64::MIN;
    }
    pub fn silence(&mut self) {
        self.ringing = None;
    }
    /// Adds the click at a frame of the song. The levels are for the
    /// metronome and the count-in.
    pub fn mix(&mut self, at: i64, frame: &mut Frame, [song, count]: [f32; 2]) {
        let hits = &self.plan.hits;
        if at != self.expected {
            self.next = hits.partition_point(|h| h.0 < at);
        }
        self.expected = at + 1;
        while let Some(&(hit, accent)) = hits.get(self.next)
            && hit <= at
        {
            self.next += 1;
            let level = if hit < self.plan.until { count } else { song };
            if level > 0. {
                self.ringing = Some((accent.into(), 0, level));
            }
        }
        if let Some((tap, i, level)) = &mut self.ringing {
            match self.taps[*tap].get(*i) {
                Some(v) => {
                    *i += 1;
                    *frame = frame.map(|x| (x + v * *level).clamp(-1., 1.));
                }
                None => self.ringing = None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::Range;

    const RATE: u32 = 48_000;

    fn song() -> Project {
        let mut p = Project::demo();
        p.bpm = 120.;
        p.repeat = false;
        p
    }
    fn hits(p: &Project, count: Option<CountIn>, range: Range<i64>) -> Vec<(i64, bool)> {
        let plan = Plan::new(p, count, RATE);
        let inside = plan.hits.into_iter().filter(|h| range.contains(&h.0));
        inside.collect()
    }

    #[test]
    fn clicks_follow_meter_and_tempo_changes() {
        let mut p = song();
        p.set_meter(2, Some(Signature::new(7, 8))).unwrap();
        p.tempo = vec![TempoChange {
            beat: 7.5,
            bpm: 60.,
            ramp: false,
        }]
        .into();
        // Bar 1 in 4/4, bar 2 in 7/8, then half the tempo.
        let mut expected: Vec<_> = (0..4).map(|i| (i * 24_000, i == 0)).collect();
        expected.extend((0..7).map(|i| (96_000 + i * 12_000, i == 0)));
        expected.extend((0..2).map(|i| (180_000 + i * 24_000, i == 0)));
        assert_eq!(hits(&p, None, 0..228_000), expected);
        // Every bar of the longest song in the shortest beats fits.
        p.set_meter(1, Some(Signature::new(16, 16))).unwrap();
        p.set_meter(2, None).unwrap();
        assert_eq!(Plan::new(&p, None, RATE).hits.len(), 16_384);
    }

    #[test]
    fn a_count_in_runs_up_to_the_start_and_can_begin_before_bar_one() {
        let p = song();
        let count = CountIn { start: 0., bars: 1 };
        assert_eq!(count.lead(&p), (0., 2.));
        let plan = Plan::new(&p, Some(count), RATE);
        assert_eq!((plan.lead, plan.until), (96_000, 0));
        assert_eq!(
            hits(&p, Some(count), -96_000..1),
            [
                (-96_000, true),
                (-72_000, false),
                (-48_000, false),
                (-24_000, false),
                (0, true)
            ]
        );
        let later = CountIn { start: 6., bars: 2 };
        assert_eq!(later.lead(&p), (0., 4.));
        let plan = Plan::new(&p, Some(later), RATE);
        assert_eq!((plan.lead, plan.until), (48_000, 144_000));
        let inside = CountIn {
            start: 10.,
            bars: 1,
        };
        assert_eq!(inside.lead(&p), (6., 2.));
        assert_eq!(Plan::new(&p, Some(inside), RATE).lead, 0);
    }

    /// What the live renderer hands to the device, and the beat of each block.
    fn live(p: &Project, count: Option<CountIn>, levels: [f32; 2], n: usize) -> Vec<Block> {
        let meter = Arc::new(Meter::default());
        meter.generation.store(1, Relaxed);
        for (to, level) in meter.click.iter().zip(levels) {
            to.store(level.to_bits(), Relaxed);
        }
        let (send, mut recv) = rtrb::RingBuffer::new(queue_capacity(RATE));
        let (control, _worker) = live::launch(send, RATE, meter).unwrap();
        control
            .send(Command {
                exact_end: Some(MAX_BEATS),
                project: p.clone(),
                beat: count.map_or(0., |c| c.lead(p).0),
                count,
                playing: true,
                jump: true,
                generation: 1,
                epoch: 0,
            })
            .unwrap();
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            match recv.pop() {
                Ok(block) => out.push(block),
                Err(_) => thread::sleep(Duration::from_micros(200)),
            }
        }
        out
    }
    fn frames(blocks: &[Block]) -> Vec<Frame> {
        blocks.iter().flat_map(|b| b.frames).collect()
    }

    #[test]
    fn a_count_in_never_moves_the_song() {
        // Automation, a glide and a meter change all sit at the very start.
        let mut p = song();
        p.tempo = vec![TempoChange {
            beat: 8.,
            bpm: 150.,
            ramp: true,
        }]
        .into();
        let volume = p.tracks[0].automation.lane_mut(AutomationTarget::Volume);
        volume.points = vec![AutomationPoint::new(0., -30.), AutomationPoint::new(4., 0.)].into();
        let plain = live(&p, None, [0.; 2], 200);
        let count = CountIn { start: 0., bars: 1 };
        let counted = live(&p, Some(count), [0., 1.], 575);
        let (plain, heard) = (frames(&plain), frames(&counted));
        let first = |f: &[Frame]| f.iter().position(|f| f[0].abs() > 0.01).unwrap();
        assert!(first(&heard) < 48, "the first click is at once");
        // One 4/4 bar at 120 BPM.
        let after = &heard[96_000..][..plain.len()];
        let tail = 45 * 48;
        assert_eq!(after[tail..], plain[tail..]);
        assert!((counted[0].beat + 4.).abs() < 1e-3, "{}", counted[0].beat);
        assert!(counted[374].beat < 0. && counted[376].beat >= 0.);
        assert!(counted[..375].iter().all(|b| b.levels.mix == [0.; 2]));
    }

    #[test]
    fn the_metronome_is_heard_but_not_measured() {
        let p = song();
        let plain = live(&p, None, [0.; 2], 300);
        let clicked = live(&p, None, [1., 1.], 300);
        assert!(
            plain
                .iter()
                .zip(&clicked)
                .all(|(a, b)| a.levels.mix == b.levels.mix)
        );
        let (a, b) = (frames(&plain), frames(&clicked));
        let differs = |r: Range<usize>| a[r.clone()] != b[r];
        for beat in 0..3 {
            let at = beat * 24_000;
            assert!(differs(at..at + 1000), "beat {beat}");
            assert!(!differs(at + 45 * 48..at + 24_000), "beat {beat}");
        }
    }

    #[test]
    fn a_loop_clicks_again_from_its_start() {
        let mut click = Click::new(RATE);
        let mut p = song();
        p.meter = MeterMap::default();
        click.install(&mut Plan::new(&p, None, RATE));
        let mut heard = 0;
        for pass in 0..3 {
            for at in 96_000..98_400 {
                let mut f = [0.; 2];
                click.mix(at, &mut f, [1., 0.]);
                heard += usize::from(f[0].abs() > 0.4);
            }
            assert!(heard > pass * 5, "pass {pass}");
        }
    }
}
