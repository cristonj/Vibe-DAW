//! What is playing right now, for the spectrum and loudness displays. The render
//! worker writes and the interface reads whenever it draws. Neither waits.
use super::*;

const FRAMES: usize = 1 << 15;

/// The mix and one chosen channel, side by side.
pub(super) struct Scope {
    ring: Box<[[AtomicU32; 4]]>,
    head: AtomicU32,
    /// The channel to follow, by position in the song.
    pub channel: AtomicU32,
    rate: u32,
}
impl Scope {
    pub fn new(rate: u32) -> Self {
        Self {
            ring: (0..FRAMES).map(|_| Default::default()).collect(),
            head: 0.into(),
            channel: u32::MAX.into(),
            rate,
        }
    }
    pub fn write(&self, mix: &[Frame], channel: &[Frame]) {
        let head = self.head.load(Relaxed);
        for (i, (a, b)) in mix.iter().zip(channel).enumerate() {
            let slot = &self.ring[(head as usize + i) % FRAMES];
            for (to, from) in slot.iter().zip([a[0], a[1], b[0], b[1]]) {
                to.store(from.to_bits(), Relaxed);
            }
        }
        self.head
            .store(head.wrapping_add(mix.len() as u32), Release);
    }
    /// Frames written since `from`, oldest first. A reader that fell behind
    /// starts over with the most recent half.
    fn read(&self, from: &mut u32) -> (Vec<Frame>, Vec<Frame>) {
        let head = self.head.load(Acquire);
        if head.wrapping_sub(*from) as usize > FRAMES / 2 {
            *from = head.wrapping_sub((FRAMES / 2) as u32).min(head);
        }
        let count = head.wrapping_sub(*from) as usize;
        let mut out = (Vec::with_capacity(count), Vec::with_capacity(count));
        for i in 0..count {
            let slot = &self.ring[(*from as usize + i) % FRAMES];
            let [a, b, c, d] = std::array::from_fn(|k| f32::from_bits(slot[k].load(Relaxed)));
            out.0.push([a, b]);
            out.1.push([c, d]);
        }
        *from = head;
        out
    }
}

/// Readings of the song as it plays. They start over with each playback.
#[derive(Default)]
pub struct Listener {
    generation: u32,
    from: u32,
    channel: u32,
    pub mix: Option<crate::dsp::live::Live>,
    pub track: Option<crate::dsp::live::Live>,
}
impl Listener {
    /// What was last heard on the mix, or on one track.
    pub fn last(&self, channel: Option<usize>) -> Option<&crate::dsp::live::Live> {
        match channel {
            None => self.mix.as_ref(),
            Some(i) => self.track.as_ref().filter(|_| self.channel == i as u32),
        }
    }
    /// Show this render as if it had just played on a track.
    pub fn example(&mut self, channel: usize, frames: &[[f32; 2]]) {
        let mut live = crate::dsp::live::Live::new(48_000);
        live.hear(frames);
        self.channel = channel as u32;
        self.track = Some(live);
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
impl Player {
    /// Read everything that was rendered since the last call. `channel` is the
    /// track to follow beside the mix.
    pub fn listen(&self, to: &mut Listener, channel: Option<usize>) {
        let scope = &self.meter.scope;
        let channel = channel.map_or(u32::MAX, |i| i as u32);
        scope.channel.store(channel, Relaxed);
        let generation = self.meter.generation.load(Relaxed);
        if to.mix.is_none() || to.generation != generation {
            to.generation = generation;
            to.from = scope.head.load(Acquire);
            to.mix = Some(crate::dsp::live::Live::new(scope.rate));
            to.track = None;
        }
        if to.channel != channel || to.track.is_none() {
            to.channel = channel;
            to.track = (channel != u32::MAX).then(|| crate::dsp::live::Live::new(scope.rate));
        }
        let (mix, track) = scope.read(&mut to.from);
        for (live, frames) in [(&mut to.mix, mix), (&mut to.track, track)] {
            if let Some(live) = live {
                live.hear(&frames);
            }
        }
    }
}

#[test]
fn reader_gets_every_frame_once_and_recovers_after_falling_behind() {
    let scope = Scope::new(48_000);
    let block = |v: usize| [[v as f32, -(v as f32)]; BLOCK];
    let mut from = 0;
    scope.write(&block(1), &block(2));
    scope.write(&block(3), &block(4));
    let (mix, track) = scope.read(&mut from);
    assert_eq!((mix.len(), track.len()), (2 * BLOCK, 2 * BLOCK));
    assert_eq!(
        (mix[0], mix[BLOCK], track[BLOCK]),
        ([1., -1.], [3., -3.], [4., -4.])
    );
    assert!(scope.read(&mut from).0.is_empty());
    for i in 0..FRAMES / BLOCK {
        scope.write(&block(i), &block(i));
    }
    let (mix, _) = scope.read(&mut from);
    assert_eq!(mix.len(), FRAMES / 2);
    assert_eq!(mix.last().unwrap()[0], (FRAMES / BLOCK - 1) as f32);
}
