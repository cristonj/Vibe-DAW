//! The UI replaces a pending snapshot. A compiler owns all project inspection,
//! sorting, effect storage and reclamation. Only prepared changes cross into
//! the audio renderer. The device callback only sees finished audio blocks.
use super::*;

pub(super) struct Mix {
    pub(super) audible: bool,
    pub(super) levels: automation::Levels,
    pub(super) motion: Option<Box<automation::Motion>>,
    pub(super) buffer: Vec<Frame>,
}

pub(super) fn needs_tail(t: &Track) -> bool {
    wet(t) || t.inserts.iter().any(|slot| !slot.bypass)
}

pub(super) fn wet(t: &Track) -> bool {
    [AutomationTarget::Delay, AutomationTarget::Space]
        .into_iter()
        .any(|target| {
            t.automation
                .active()
                .find(|lane| lane.target == target)
                .map_or_else(
                    || target.base(t) > 0.,
                    |lane| lane.points.iter().any(|p| p.value > 0.),
                )
        })
}

impl Mix {
    pub(super) fn prepare(t: &Track, rate: u32, spb: f64, audible: bool, was_wet: bool) -> Self {
        let base = AutomationTarget::ALL.map(|target| target.base(t));
        // The maximum tap is three quarters of a beat at 30 BPM. Reserve
        // once when an effect is enabled. No resizing during tempo drags.
        let buffer = if wet(t) && !was_wet {
            vec![[0.; 2]; rate as usize * 3 / 2 + 1]
        } else {
            Vec::new()
        };
        Self {
            audible,
            levels: automation::levels(base, rate, audible),
            motion: automation::Motion::prepare(t, base, spb, audible),
            buffer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiler_skips_scores_outside_the_edit_and_invalidates_cached_swing() {
        let mut compiler = Compiler::default();
        let mut a = crate::performance::dense();
        let mut b = a.clone();
        b.tracks[3].volume_db -= 1.;
        let fader = compiler.prepare(&a, &b, 48000);
        assert_eq!(fader.changes.len(), 1);
        assert!(fader.changes[0].score.is_none() && fader.channels.is_empty());
        a = b.clone();
        b.swing = 0.5;
        assert!(compiler.prepare(&a, &b, 48000).changes.is_empty());
        a = b.clone();
        b.tracks[7].clips[0].notes[0].start = 0.25;
        let local = compiler.prepare(&a, &b, 48000);
        assert_eq!(local.changes.len(), 1);
        assert_eq!(local.changes[0].index, 7);
        assert_eq!(local.changes[0].score.as_ref().unwrap().len(), 2048);
        a = b.clone();
        b.swing = 1.;
        let swung = compiler.prepare(&a, &b, 48000);
        assert_eq!(swung.changes.len(), 1);
        assert_eq!(swung.changes[0].index, 7);
        assert!(
            swung.changes[0].score.as_ref().unwrap()[0].start
                > local.changes[0].score.as_ref().unwrap()[0].start
        );
        a = b.clone();
        b.tracks[7].clips[0].notes[0].start = 0.;
        compiler.prepare(&a, &b, 48000);
        a = b.clone();
        b.swing = 0.;
        assert!(compiler.prepare(&a, &b, 48000).changes.is_empty());
    }

    // Same instrument throughout. Only identity tells these tracks apart.
    fn echoes() -> Project {
        let mut p = Project {
            bpm: 120.,
            ..Project::default()
        };
        for (pitch, delay) in [(36, 0.9), (60, 0.6), (67, 0.4)] {
            let mut t = Track::new("Keys", Sound::Keys);
            t.volume_db = -12.;
            t.cutoff = 900.;
            t.delay = delay;
            let mut c = Clip::new("Stab", 0., 4.);
            c.add(pitch, 0., 0.25, 0.8);
            t.clips.push(c);
            p.tracks.push(t);
        }
        p
    }

    #[test]
    fn removing_a_track_keeps_the_echoes_of_identical_survivors() {
        let mut p = echoes();
        let mut live = Renderer::new(&p, 48000, true);
        let mut alone = p.clone();
        alone.tracks.remove(0);
        // Never had the first track, and is never edited.
        let mut reference = Renderer::new(&alone, 48000, true);
        // The notes end at frame 6000. Their first echo starts at 18000.
        for _ in 0..12000 {
            live.next();
            reference.next();
        }
        let mut history = History::default();
        for step in 0..4 {
            let old = p.clone();
            match step {
                0 => {
                    history.record(p.clone(), Selection::default(), false);
                    p.tracks.remove(0);
                }
                1 | 2 => {
                    history.step(&mut p, Selection::default(), step == 2);
                }
                _ => p.tracks.reverse(),
            }
            assert_eq!(p.tracks.len(), if step == 1 { 3 } else { 2 });
            live.refresh(&old, &p);
            assert!(live.tracks.iter().map(|t| t.0).eq(0..p.tracks.len()));
            let mut peak = 0_f32;
            for _ in 0..9000 {
                let heard = live.next().unwrap();
                assert_eq!(heard, reference.next().unwrap(), "step {step}");
                peak = peak.max(heard[0].abs());
            }
            // The removal and the undo both land within the first echo.
            assert!(step > 1 || peak > 0.01, "nothing was heard in step {step}");
        }
    }

    #[test]
    fn moved_tracks_keep_their_cached_swing() {
        let mut a = echoes();
        a.tracks[1].clips[0].notes[0].start = 0.25;
        let mut b = a.clone();
        b.swing = 0.5;
        let mut compiler = Compiler::default();
        let swung = compiler.prepare(&a, &b, 48000);
        assert!(swung.moves.is_none());
        assert_eq!(swung.changes.len(), 1);
        a = b.clone();
        b.tracks.remove(0);
        let removed = compiler.prepare(&a, &b, 48000);
        assert!(removed.changes.is_empty() && removed.channels.is_empty());
        assert_eq!(removed.moves.as_ref().unwrap().len(), 2);
        a = b.clone();
        b.swing = 1.;
        let swung = compiler.prepare(&a, &b, 48000);
        assert_eq!(swung.changes.len(), 1);
        assert_eq!(swung.changes[0].index, 0);
    }

    #[test]
    fn track_identity_is_persistent_but_not_musical() {
        let t = echoes().tracks.remove(0);
        assert!(t.same_identity(&t.clone()));
        let text = serde_json::to_string(&t).unwrap();
        assert!(text.contains("\"id\""));
        let loaded: Track = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded, t);
        assert!(loaded.same_identity(&t));
        assert_eq!(loaded, t.duplicate_channel());
    }

    #[test]
    fn latest_drag_keeps_a_pending_seek_but_cannot_resurrect_a_stop() {
        let (wake, _requests) = mpsc::sync_channel(1);
        let control = Control {
            pending: Pending::default(),
            wake,
        };
        let send = |beat, jump, generation, playing| {
            control
                .send(Command {
                    project: Project::default(),
                    beat,
                    jump,
                    generation,
                    epoch: 0,
                    playing,
                })
                .unwrap()
        };
        send(21., true, 1, true);
        send(0., false, 1, true);
        assert_eq!(control.pending.lock().unwrap().as_ref().unwrap().beat, 21.);
        send(0., true, 2, false);
        let last = control.pending.lock().unwrap().take().unwrap();
        assert!(!last.playing);
        assert_eq!(last.beat, 0.);
    }
}

struct TrackEdit {
    index: usize,
    score: Option<Vec<Event>>,
    rack: rack::Update,
    mix: Mix,
}
pub(super) struct Edit {
    spb: f64,
    end: u64,
    cycle: Option<(u64, u64)>,
    graph: Vec<(usize, Routing, f32)>,
    master: f32,
    changes: Vec<TrackEdit>,
    // New channels go in, retired ones come out via the same allocation. It
    // also has room for every old channel while the tracks are rearranged.
    channels: Vec<(usize, Channel)>,
    // Set only when tracks were added, removed, replaced or reordered. Over the
    // new channels followed by the old ones, swapping each position with its
    // entry here leaves the final track order in front.
    moves: Option<Vec<usize>>,
}

// Where each track was before the edit, if its channel can carry on. Almost
// every edit leaves tracks in place, so try the same index first. An old
// channel is claimed only once, even if a project holds two clones of a track.
fn survivors(before: &[Track], after: &[Track]) -> [Option<usize>; MAX_TRACKS] {
    let mut used = [false; MAX_TRACKS];
    let mut from = [None; MAX_TRACKS];
    for (index, t) in after.iter().enumerate() {
        let matches =
            |i: usize| !used[i] && before[i].same_identity(t) && before[i].sound == t.sound;
        let found = std::iter::once(index)
            .filter(|&i| i < before.len())
            .chain(0..before.len())
            .find(|&i| matches(i));
        if let Some(i) = found {
            used[i] = true;
            from[index] = found;
        }
    }
    from
}

// Only alternate sixteenth notes can move when swing changes. Cache that
// property per score until its clips change, including across rapid drags.
pub(super) struct Compiler {
    swing: [Option<bool>; MAX_TRACKS],
}
impl Default for Compiler {
    fn default() -> Self {
        Self {
            swing: [None; MAX_TRACKS],
        }
    }
}
impl Compiler {
    pub(super) fn prepare(&mut self, before: &Project, after: &Project, rate: u32) -> Edit {
        let spb = rate as f64 * 60. / after.bpm as f64;
        let frame = |beat: f32| (beat as f64 * spb).round() as u64;
        let active = audibility(after);
        let previous = audibility(before);
        let mut changes = Vec::with_capacity(after.tracks.len());
        let mut channels = Vec::new();
        let samples_changed = before.samples != after.samples;
        let from = survivors(&before.tracks, &after.tracks);
        self.swing = from.map(|old| old.and_then(|i| self.swing[i]));
        for (index, t) in after.tracks.iter().enumerate() {
            let audible = active[index];
            let Some(old) = from[index].map(|i| &before.tracks[i]) else {
                channels.push((index, Channel::new(t, after, rate, spb, audible)));
                continue;
            };
            let changed_clips = old.clips != t.clips;
            if changed_clips {
                self.swing[index] = None;
            }
            let score_changed = changed_clips
                || before.bpm != after.bpm
                || (samples_changed && t.sound == Sound::Audio)
                || (before.swing != after.swing
                    && *self.swing[index].get_or_insert_with(|| {
                        t.clips
                            .iter()
                            .any(|c| !c.muted && c.notes.iter().any(|note| swung(note.start)))
                    }));
            let plugin_clock_changed =
                !t.inserts.is_empty() && (before.bpm != after.bpm || before.meter != after.meter);
            if score_changed
                || old != t
                || previous[from[index].unwrap()] != audible
                || plugin_clock_changed
            {
                changes.push(TrackEdit {
                    index,
                    rack: rack::Update::prepare(old, t, after, rate, spb, plugin_clock_changed),
                    score: score_changed.then(|| Channel::score(t, after, rate, spb)),
                    mix: Mix::prepare(t, rate, spb, audible, wet(old)),
                });
            }
        }
        let structural = before.tracks.len() != after.tracks.len()
            || (0..after.tracks.len()).any(|i| from[i] != Some(i));
        let moves = structural.then(|| {
            channels.reserve(before.tracks.len());
            let added = channels.len();
            let mut pool: Vec<_> = (0..added + before.tracks.len()).collect();
            let mut new = 0..added;
            (0..after.tracks.len())
                .map(|to| {
                    let wanted = match from[to] {
                        Some(old) => added + old,
                        None => new.next().unwrap(),
                    };
                    let at = pool.iter().position(|&i| i == wanted).unwrap();
                    pool.swap(to, at);
                    at
                })
                .collect()
        });
        let tail = if after.tracks.iter().any(needs_tail) {
            2 * rate as u64
        } else {
            0
        };
        Edit {
            spb,
            end: frame(after.beats()) + tail,
            cycle: after
                .repeat
                .then(|| (frame(after.loop_start), frame(after.loop_end))),
            graph: graph(after, rate),
            master: db(after.master_db),
            changes,
            channels,
            moves,
        }
    }
}
impl Edit {
    // This runs between blocks. Swap storage back into this message so it
    // can be released by the compiler even when removing a huge sample.
    pub(super) fn apply(&mut self, engine: &mut Renderer) {
        let rate = engine.rate as u32;
        if engine.spb != self.spb {
            engine.position = (engine.position as f64 * self.spb / engine.spb).round() as u64;
            engine.spb = self.spb;
        }
        engine.cycle = self.cycle;
        engine.end = self.end;
        std::mem::swap(&mut engine.graph, &mut self.graph);
        engine.master.set([self.master], rate);
        // Put channels in their new order first. Changes use the new indices.
        // Both lists already have the capacity, so this only moves memory.
        if let Some(moves) = &self.moves {
            for (_, channel) in &mut self.channels {
                channel.seek(engine.position, false);
            }
            self.channels.append(&mut engine.tracks);
            for (to, &at) in moves.iter().enumerate() {
                self.channels.swap(to, at);
            }
            engine.tracks.extend(self.channels.drain(..moves.len()));
            for (i, (index, _)) in engine.tracks.iter_mut().enumerate() {
                *index = i;
            }
        }
        for e in &mut self.changes {
            let ch = &mut engine.tracks[e.index].1;
            let waking = e.mix.audible && !ch.audible && ch.gain.left == 0;
            ch.echo = (self.spb * 0.75) as usize;
            if let Some(events) = &mut e.score {
                ch.install_score(events, engine.position, waking);
            } else if waking {
                ch.seek(engine.position, true);
            }
            e.rack.install(ch, engine.position);
            ch.mix(&mut e.mix, rate);
        }
    }
}

// Keeping a single pending snapshot bounds memory during long, fast drags.
// The mutex is shared only by the editor and the compiler.
type Pending = Arc<std::sync::Mutex<Option<Command>>>;
pub(super) struct Control {
    pending: Pending,
    wake: mpsc::SyncSender<()>,
}
impl Control {
    pub(super) fn send(&self, mut command: Command) -> std::result::Result<(), ()> {
        let mut slot = self.pending.lock().map_err(|_| ())?;
        if let Some(last) = &*slot
            && last.generation == command.generation
            && last.jump
            && !command.jump
        {
            command.beat = last.beat;
            command.jump = true;
        }
        let old = slot.replace(command);
        drop(slot);
        drop(old);
        match self.wake.try_send(()) {
            Err(mpsc::TrySendError::Disconnected(())) => Err(()),
            _ => Ok(()),
        }
    }
}

enum Update {
    Replace(Option<Box<Renderer>>),
    Change(Edit, Option<f32>),
}
struct Ready {
    generation: u32,
    epoch: u32,
    update: Update,
}

pub(super) fn launch(
    send: rtrb::Producer<Block>,
    rate: u32,
    meter: Arc<Meter>,
) -> Result<(Control, thread::JoinHandle<()>)> {
    let pending = Pending::default();
    let (wake, requests) = mpsc::sync_channel(1);
    let tx = Control {
        pending: pending.clone(),
        wake,
    };
    // A handoff always carries its own return slot. The renderer never
    // waits for the compiler or drops the old project, even when overloaded.
    let (mut incoming, ready) = rtrb::RingBuffer::new(1);
    let (retire, mut returned) = rtrb::RingBuffer::new(1);
    let worker = thread::Builder::new()
        .name("Vibe audio".into())
        .spawn(move || render(send, ready, retire, meter, rate))?;
    let render_thread = worker.thread().clone();
    thread::Builder::new()
        .name("Vibe score".into())
        .spawn(move || {
            #[cfg(target_os = "macos")]
            mac_timing::editing();
            let mut previous: Option<Command> = None;
            let mut compiler = Compiler::default();
            while requests.recv().is_ok() {
                let Some(command) = pending.lock().unwrap().take() else {
                    continue;
                };
                let update = if !command.playing {
                    Update::Replace(None)
                } else if let Some(old) = &previous
                    && old.generation == command.generation
                    && old.playing
                {
                    Update::Change(
                        compiler.prepare(&old.project, &command.project, rate),
                        command.jump.then_some(command.beat),
                    )
                } else {
                    compiler = Compiler::default();
                    let mut player = Box::new(Renderer::new(&command.project, rate, true));
                    player.seek(command.beat);
                    Update::Replace(Some(player))
                };
                let generation = command.generation;
                let epoch = command.epoch;
                previous = command.playing.then_some(command);
                if incoming
                    .push(Ready {
                        generation,
                        epoch,
                        update,
                    })
                    .is_err()
                {
                    break;
                }
                render_thread.unpark();
                while returned.pop().is_err() {
                    if returned.is_abandoned() {
                        return;
                    }
                    audio_wait(Duration::from_micros(200));
                }
            }
            drop(incoming);
            render_thread.unpark();
        })?;
    Ok((tx, worker))
}

/// A short overlap on a transport jump, kept entirely on the render thread.
/// Capture only when a jump is committed. Repeated requests before the next
/// block share the same outgoing audio. No extra work on the device callback.
pub(super) struct SeekBlend {
    tail: [Frame; BLOCK],
    len: usize,
}
impl SeekBlend {
    pub(super) fn new() -> Self {
        Self {
            tail: [[0.; 2]; BLOCK],
            len: 0,
        }
    }
    pub(super) fn capture(&mut self, renderer: &mut Renderer) {
        if self.len != 0 {
            return;
        }
        self.len = ((renderer.rate * 0.003).round() as usize).clamp(2, BLOCK);
        for sample in &mut self.tail[..self.len] {
            *sample = renderer.next().unwrap_or_default();
        }
    }
    pub(super) fn apply(&mut self, frames: &mut [Frame; BLOCK]) {
        if self.len == 0 {
            return;
        }
        let span = (self.len - 1) as f32;
        for (i, s) in frames[..self.len].iter_mut().enumerate() {
            let t = i as f32 / span;
            let a = t * t * (3. - 2. * t);
            for (channel, from) in s.iter_mut().zip(self.tail[i]) {
                *channel = from * (1. - a) + *channel * a;
            }
        }
        self.len = 0;
    }
}

/// A delayed device can ask for the entire backlog in one burst. Keep
/// rendering at the sample rate during that gap, bounded by the preallocated
/// ring. Infer consumption on the producer side without clock reads or
/// additional atomic operations in the device callback.
#[derive(Default)]
struct DevicePace {
    expected: usize,
    last_drain: Option<std::time::Instant>,
}
impl DevicePace {
    /// Several device periods can arrive between two renderer wakeups. The
    /// first drained block resets the running backlog, so remember the size
    /// of that catch-up burst before resetting it. Tolerate one extra block
    /// across ordinary callback boundaries without increasing latency.
    fn observe_drain(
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

    fn backlog(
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
    assert!(queued > max_render_lead(48_000));
    assert_eq!(queue_target(48_000, 480), base);
    assert_eq!(
        clock.backlog(start + block * 31, queued - 30, 480, block),
        0
    );
}

/// Track scheduling and synthesis time on the renderer only. Keep a short lead
/// when the system is healthy. If one block consumes most of its deadline, or
/// the OS wakes us late, replenish an extra margin before the next burst.
struct RenderLead {
    last: Option<std::time::Instant>,
    block: Duration,
    threshold: Duration,
    primed: bool,
    extra: usize,
    stable: u32,
    decay: u32,
}
impl RenderLead {
    fn new(rate: u32) -> Self {
        let block = Duration::from_secs_f64(BLOCK as f64 / rate as f64);
        Self {
            last: None,
            block,
            threshold: block.mul_f32(0.65),
            primed: false,
            extra: 0,
            stable: 0,
            decay: (rate / BLOCK as u32).max(1),
        }
    }
    fn reserve(&mut self, margin: usize, base: usize, limit: usize) {
        self.extra = self.extra.max(margin).min(limit.saturating_sub(base));
        self.stable = 0;
    }
    fn observe(&mut self, elapsed: Duration, queued: usize, base: usize, limit: usize) {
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
    fn target(&mut self, base: usize, queued: usize, limit: usize) -> usize {
        self.primed |= queued >= base;
        if let Some(start) = self.last.take() {
            self.observe(start.elapsed(), queued, base, limit);
        }
        (base + self.extra).min(limit)
    }
    // Coalesced timers can drain the ring even if every render was fast.
    // Reserve for one late renderer wake and a catch-up burst from the device.
    fn observe_wait(&mut self, elapsed: Duration, base: usize, limit: usize) {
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

fn render(
    mut output: rtrb::Producer<Block>,
    mut ready: rtrb::Consumer<Ready>,
    mut retire: rtrb::Producer<Ready>,
    meter: Arc<Meter>,
    rate: u32,
) {
    #[cfg(windows)]
    let _priority = priority::AudioTask::register();
    #[cfg(target_os = "macos")]
    mac_timing::playback();
    #[cfg(target_os = "macos")]
    let mut activity = None;
    let mut renderer = None;
    let mut blend = SeekBlend::new();
    let mut lead = RenderLead::new(rate);
    let normal_limit = max_render_lead(rate).min(output.buffer().capacity());
    let mut pace = DevicePace::default();
    let mut generation = 0;
    let mut epoch = 0;
    let mut ended = false;
    loop {
        if output.is_abandoned() || ready.is_abandoned() {
            return;
        }
        // When a burst of callbacks drains the queue, replenish it before
        // spending the next block's budget on an edit. Transport changes
        // still supersede the old generation immediately.
        let queued = output.buffer().capacity() - output.slots();
        let period = meter.period.load(Relaxed);
        let base = queue_target(rate, period);
        let lead_limit = normal_limit.max(base);
        if !ended && renderer.is_some() && generation == meter.generation.load(Relaxed) {
            pace.observe_drain(queued, period, &mut lead, base, lead_limit);
        }
        let target = lead.target(base, queued, lead_limit);
        let target = {
            let backlog = pace.backlog(std::time::Instant::now(), queued, period, lead.block);
            (target + backlog).min(output.buffer().capacity())
        };
        let urgent = renderer.is_some()
            && !ended
            && generation == meter.generation.load(Relaxed)
            && queued < target.div_ceil(2);
        if !urgent && let Ok(mut job) = ready.pop() {
            if job.generation == meter.generation.load(Relaxed) {
                generation = job.generation;
                epoch = job.epoch;
                match &mut job.update {
                    Update::Replace(next) => {
                        std::mem::swap(&mut renderer, next);
                        lead.primed = false;
                        blend.len = 0;
                        ended = false;
                    }
                    Update::Change(update, jump) => {
                        if let Some(r) = renderer.as_mut() {
                            if jump.is_some() && !ended {
                                blend.capture(r);
                            }
                            update.apply(r);
                            if let Some(beat) = jump {
                                r.seek(*beat);
                                ended = false;
                            }
                        }
                    }
                }
                #[cfg(test)]
                meter.applied.fetch_add(1, Relaxed);
            }
            // There can only be one outstanding job in either direction.
            if retire.push(job).is_err() {
                return;
            }
        }
        let Some(engine) = renderer
            .as_mut()
            .filter(|_| !ended && generation == meter.generation.load(Relaxed))
        else {
            #[cfg(target_os = "macos")]
            drop(activity.take());
            // Paused time cannot create a backlog on the next transport start.
            pace = DevicePace::default();
            lead = RenderLead::new(rate);
            thread::park_timeout(Duration::from_millis(100));
            continue;
        };
        #[cfg(target_os = "macos")]
        activity.get_or_insert_with(mac_timing::PlaybackActivity::start);
        if queued >= target {
            let start = std::time::Instant::now();
            audio_wait(Duration::from_millis(1));
            lead.observe_wait(start.elapsed(), base, lead_limit);
            continue;
        }
        lead.last = Some(std::time::Instant::now());
        let mut b = Block {
            frames: [[0.; 2]; BLOCK],
            beat: engine.beat(),
            generation,
            epoch,
            peak: 0.,
            levels: [0.; MAX_TRACKS],
            finished: false,
        };
        for f in &mut b.frames {
            let Some(frame) = engine.next() else {
                b.finished = true;
                break;
            };
            b.peak = b.peak.max(frame[0].abs()).max(frame[1].abs());
            *f = frame;
        }
        blend.apply(&mut b.frames);
        b.levels = engine.peaks;
        engine.peaks.fill(0.);
        ended = b.finished;
        if output.push(b).is_err() {
            return;
        }
        pace.expected += 1;
    }
}

#[cfg(windows)]
mod priority {
    use windows_sys::{
        Win32::{
            Foundation::HANDLE,
            System::Threading::{AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW},
        },
        core::w,
    };

    pub(super) struct AudioTask(HANDLE);
    impl AudioTask {
        pub(super) fn register() -> Self {
            let mut index = 0;
            // SAFETY: The static task name is NUL-terminated. The OS writes
            // the task index synchronously and may decline registration.
            Self(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) })
        }
    }
    impl Drop for AudioTask {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: This handle stays on the registering thread, where
                // it is reverted exactly once, before the worker exits.
                unsafe {
                    AvRevertMmThreadCharacteristics(self.0);
                }
            }
        }
    }
}
