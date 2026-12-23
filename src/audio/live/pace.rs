use super::*;
/// A delayed device can ask for the entire backlog in one burst. Keep
/// rendering at the sample rate during that gap, bounded by the preallocated
/// ring. Infer consumption on the producer side without clock reads or
/// additional atomic operations in the device callback.
#[derive(Default)]
pub(super) struct DevicePace {
    pub(super) expected: usize,
    last_drain: Option<std::time::Instant>,
}
impl DevicePace {
    /// Several device periods can arrive between two renderer wakeups. The
    /// first drained block resets the running backlog, so remember the size
    /// of that catch-up burst before resetting it. Tolerate one extra block
    /// across ordinary callback boundaries without increasing latency.
    pub(super) fn observe_drain(
        &self,
        queued: usize,
        period: u32,
        lead: &mut RenderLead,
        base: usize,
        limit: usize,
    ) {
        let drained = self.expected.saturating_sub(queued);
        let normal = (period as usize).div_ceil(BLOCK).max(1);
        if drained > normal + 1 {
            lead.reserve(2 * drained, base, limit);
        }
    }

    pub(super) fn backlog(
        &mut self,
        now: std::time::Instant,
        queued: usize,
        period: u32,
        block: Duration,
    ) -> usize {
        if queued < self.expected || queued == 0 {
            self.last_drain = Some(now);
        }
        self.expected = queued;
        let since = now.duration_since(*self.last_drain.get_or_insert(now));
        let normal = (period as usize).div_ceil(BLOCK).max(1);
        if since <= block * normal as u32 {
            return 0;
        }
        let elapsed = (since.as_nanos() / block.as_nanos()) as usize;
        elapsed.saturating_sub(normal)
    }
}
#[test]
fn delayed_device_can_drain_missed_periods_without_a_permanent_latency_cost() {
    let mut clock = DevicePace::default();
    let start = std::time::Instant::now();
    let block = RenderLead::new(48_000).block;
    let mut queued = queue_target(48_000, 480);
    // A 158 ms callback delay was observed on a Mac under load. Exercise
    // a 160 ms stall without sleeping or depending on the host scheduler.
    let capacity = queue_capacity(48_000);
    let base = queued;
    assert_eq!(base, 7);
    for n in 0..=30 {
        let more = clock.backlog(start + block * n, queued, 480, block);
        assert_eq!(more, (n as usize).saturating_sub(2));
        if more > 0 {
            queued = (base + more).min(capacity);
            clock.expected += 1;
        }
    }
    assert!(queued * BLOCK >= 48 * 160 + 480);
    assert!(queued > 3 * base);
    assert_eq!(queue_target(48_000, 480), base);
    assert_eq!(
        clock.backlog(start + block * 31, queued - 30, 480, block),
        0
    );
}

/// Track scheduling and synthesis time on the renderer only. Keep a short lead
/// when the system is healthy. If one block consumes most of its deadline, or
/// the OS wakes us late, replenish an extra margin before the next burst.
pub(super) struct RenderLead {
    pub(super) last: Option<std::time::Instant>,
    pub(super) block: Duration,
    threshold: Duration,
    pub(super) primed: bool,
    extra: usize,
    stable: u32,
    decay: u32,
}
impl RenderLead {
    pub(super) fn new(rate: u32) -> Self {
        let block = Duration::from_secs_f64(BLOCK as f64 / rate as f64);
        Self {
            last: None,
            block,
            threshold: block.mul_f32(0.65),
            primed: false,
            extra: 0,
            stable: 0,
            // What was needed once is likely to be needed again.
            decay: (8 * rate / BLOCK as u32).max(1),
        }
    }
    pub(super) fn reserve(&mut self, margin: usize, base: usize, limit: usize) {
        self.extra = self.extra.max(margin).min(limit.saturating_sub(base));
        self.stable = 0;
    }
    pub(super) fn observe(&mut self, elapsed: Duration, queued: usize, base: usize, limit: usize) {
        let deficit = base.saturating_sub(queued);
        let late = elapsed > self.threshold;
        if late || (self.primed && deficit > base.div_ceil(2)) {
            let cost = elapsed
                .as_nanos()
                .div_ceil(self.block.as_nanos())
                .min(limit as u128) as usize;
            let margin = if late {
                cost + 1
            } else {
                deficit.saturating_sub(1)
            };
            self.reserve(margin, base, limit);
        } else if self.extra > 0 {
            self.stable += 1;
            if self.stable >= self.decay {
                self.extra -= 1;
                self.stable = 0;
            }
        }
    }
    pub(super) fn target(&mut self, base: usize, queued: usize, limit: usize) -> usize {
        self.primed |= queued >= base;
        if let Some(start) = self.last.take() {
            self.observe(start.elapsed(), queued, base, limit);
        }
        (base + self.extra).min(limit)
    }
    // Coalesced timers can drain the ring even if every render was fast.
    // Reserve for one late renderer wake and a catch-up burst from the device.
    pub(super) fn observe_wait(&mut self, elapsed: Duration, base: usize, limit: usize) {
        if elapsed > self.block.max(Duration::from_millis(6)) {
            let blocks = (2 * elapsed.as_nanos()).div_ceil(self.block.as_nanos());
            self.reserve(blocks.min(limit as u128) as usize, base, limit);
        }
    }
}
#[test]
fn renderer_remembers_back_to_back_device_bursts() {
    let mut lead = RenderLead::new(48_000);
    let mut pace = DevicePace {
        expected: 7,
        ..Default::default()
    };
    for consumed in 0..=3 {
        pace.observe_drain(7 - consumed, 480, &mut lead, 7, 24);
        assert_eq!(lead.target(7, 7 - consumed, 24), 7);
    }
    // A 5-block burst must be remembered even when the synthesizer is fast.
    pace.observe_drain(2, 480, &mut lead, 7, 24);
    assert_eq!(lead.target(7, 2, 24), 17);
    pace.expected = 17;
    pace.observe_drain(5, 480, &mut lead, 7, 24);
    assert_eq!(lead.target(7, 5, 24), 24);
    for _ in 0..17 * lead.decay {
        lead.observe(Duration::from_millis(1), 7, 7, 24);
    }
    assert_eq!(lead.target(7, 7, 24), 7);
}
#[test]
fn renderer_reserves_for_late_wakeups_only_while_needed() {
    let mut lead = RenderLead::new(48000);
    lead.observe_wait(Duration::from_millis(2), 7, 24);
    assert_eq!(lead.target(7, 7, 24), 7);
    lead.observe_wait(Duration::from_millis(32), 7, 24);
    assert!((19..=20).contains(&lead.target(7, 7, 24)));
    lead.observe_wait(Duration::from_millis(85), 7, 24);
    assert_eq!(lead.target(7, 7, 24), 24);
    for _ in 0..17 * lead.decay {
        lead.observe(Duration::from_millis(1), 7, 7, 24);
    }
    assert_eq!(lead.target(7, 7, 24), 7);
}
#[test]
fn renderer_recovers_margin_then_returns_to_normal_latency() {
    let mut lead = RenderLead::new(48000);
    lead.observe(Duration::from_millis(1), 4, 5, 12);
    assert_eq!(lead.extra, 0);
    lead.observe(Duration::from_millis(4), 3, 5, 12);
    assert_eq!(lead.extra, 2);
    lead.observe(Duration::from_millis(100), 1, 5, 12);
    assert_eq!(lead.extra, 7);
    for _ in 0..7 * lead.decay {
        lead.observe(Duration::from_millis(1), 6, 5, 12);
    }
    assert_eq!(lead.extra, 0);
}
