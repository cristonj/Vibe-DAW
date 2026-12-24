//! The UI replaces a pending snapshot. A compiler owns all project inspection,
//! sorting, effect storage and reclamation. Only prepared changes cross into
//! the audio renderer. The device callback only sees finished audio blocks.
use super::*;

pub(super) struct Mix {
    pub(super) strip: Option<Box<strip::Strip>>,
    pub(super) frozen: bool,
    pub(super) sound: Sound,
    pub(super) audible: bool,
    pub(super) levels: automation::Levels,
    pub(super) motion: Option<Box<automation::Motion>>,
    pub(super) buffer: Vec<Frame>,
}

// Keep legacy ambience at two seconds and include long custom returns.
pub(super) fn tail(p: &Project, rate: u32) -> u64 {
    let delay = |fx: &ChannelFx| {
        let room = fx.reverb.map_or(0., |r| r.decay + r.predelay_ms / 1000.);
        let echo = fx.echo.map_or(0., |e| {
            let repeats = (-3. / e.feedback.clamp(0.001, 0.999).log10()).ceil();
            (e.beats * 60. / p.tempo.last().map_or(p.bpm, |m| m.bpm) * repeats).min(60.)
        });
        room.max(echo) + if fx.limiter_db.is_some() { 0.001 } else { 0. }
    };
    let mut seconds = delay(&p.master_fx);
    for t in p
        .tracks
        .iter()
        .filter(|t| !t.disabled && t.frozen.is_none())
    {
        let wet = wet(t);
        if wet || t.inserts.iter().any(|s| !s.bypass) {
            seconds = seconds.max(2.)
        }
        if wet {
            seconds = seconds.max(delay(&t.fx))
        }
        if t.fx.limiter_db.is_some() {
            seconds = seconds.max(0.001)
        }
    }
    (seconds * rate as f32).ceil() as u64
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
    pub(super) fn prepare(
        t: &Track,
        rate: u32,
        clock: Clock,
        audible: bool,
        previous: Option<&Track>,
    ) -> Self {
        let base = AutomationTarget::ALL.map(|target| target.base(t));
        // The maximum tap is three quarters of a beat at 30 BPM. Reserve
        // once when an effect is enabled. No resizing during tempo drags.
        let buffer = if wet(t) && !previous.is_some_and(wet) {
            vec![[0.; 2]; rate as usize * 3 / 2 + 1]
        } else {
            Vec::new()
        };
        Self {
            strip: if t.disabled || t.frozen.is_some() {
                None
            } else {
                strip::change(
                    &t.fx,
                    rate,
                    t.automation.active().any(|l| l.target.basic().is_none()),
                    previous
                        .filter(|p| !p.disabled && p.frozen.is_none())
                        .map(|p| &p.fx),
                )
            },
            frozen: t.frozen.is_some(),
            sound: t.sound,
            audible,
            levels: automation::levels(base, rate, audible),
            motion: automation::Motion::prepare(t, base, clock, audible),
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
                    exact_end: None,
                    count: None,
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
    refined: bool,
    rack: rack::Update,
    mix: Mix,
}
pub(super) struct Edit {
    strip: Option<Box<strip::Strip>>,
    clock: Clock,
    exact_end: Option<u64>,
    end: u64,
    cycle: Option<(u64, u64)>,
    graph: Option<Vec<(usize, Routing, f32)>>,
    master: f32,
    /// The master's volume lane, if it, its base level or the tempo changed.
    fade: Option<Option<Box<automation::Motion>>>,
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
    // Without drafts, treated recordings are rendered in full before use.
    drafts: Option<drafts::Drafts>,
}
impl Default for Compiler {
    fn default() -> Self {
        Self {
            swing: [None; MAX_TRACKS],
            drafts: None,
        }
    }
}
impl Compiler {
    /// For live playback, where a long render must never hold up an edit.
    pub(super) fn live(beat: f32) -> Self {
        Self {
            drafts: Some(drafts::Drafts::new(beat)),
            ..Self::default()
        }
    }
    fn aim(&mut self, beat: f32, song: &Project) {
        if let Some(drafts) = &mut self.drafts {
            drafts.beat = beat;
            drafts.cycle = song.repeat.then_some((song.loop_start, song.loop_end));
        }
    }
    fn due(&self, song: &Project) -> bool {
        self.drafts
            .as_ref()
            .is_some_and(|d| !d.is_empty() && d.any_due(&song.clock()))
    }
    pub(super) fn prepare(&mut self, before: &Project, after: &Project, rate: u32) -> Edit {
        let clock = after.clock();
        let frame = |beat: f32| (clock.seconds(beat as f64) * rate as f64).round() as u64;
        let active = audibility(after);
        let previous = audibility(before);
        let mut changes = Vec::with_capacity(after.tracks.len());
        let mut channels = Vec::new();
        let samples_changed = before.samples != after.samples;
        let from = survivors(&before.tracks, &after.tracks);
        self.swing = from.map(|old| old.and_then(|i| self.swing[i]));
        let structural = before.tracks.len() != after.tracks.len()
            || (0..after.tracks.len()).any(|i| from[i] != Some(i));
        if structural && let Some(drafts) = &mut self.drafts {
            drafts.follow(&from[..after.tracks.len()]);
        }
        for (index, t) in after.tracks.iter().enumerate() {
            let audible = active[index];
            let mut drafts = self.drafts.as_mut();
            if let Some(drafts) = &mut drafts {
                drafts.track = index;
            }
            let Some(old) = from[index].map(|i| &before.tracks[i]) else {
                let channel = Channel::new(t, after, rate, clock.clone(), audible, drafts);
                channels.push((index, channel));
                continue;
            };
            let changed_clips = old.clips != t.clips;
            if changed_clips {
                self.swing[index] = None;
            }
            let score_changed = changed_clips
                || old.inserts.iter().any(|s| s.instrument && !s.bypass)
                    != t.inserts.iter().any(|s| s.instrument && !s.bypass)
                || old.sampler != t.sampler
                || old.tone != t.tone
                || old.frozen != t.frozen
                || old.disabled != t.disabled
                || old.sound != t.sound
                || old.keyswitches != t.keyswitches
                || before.bpm != after.bpm
                || before.tempo != after.tempo
                || (samples_changed
                    && (t.sound == Sound::Audio || t.frozen.is_some() || t.sampler.is_some()))
                || (old.swing.unwrap_or(before.swing) != t.swing.unwrap_or(after.swing)
                    && *self.swing[index].get_or_insert_with(|| {
                        t.clips
                            .iter()
                            .any(|c| !c.muted && c.notes.iter().any(|note| swung(note.start)))
                    }));
            let plugin_clock_changed = !t.inserts.is_empty()
                && (before.bpm != after.bpm
                    || before.tempo != after.tempo
                    || before.meter != after.meter);
            let refined = !score_changed && drafts.as_ref().is_some_and(|d| d.due(index, &clock));
            if refined
                || score_changed
                || old != t
                || previous[from[index].unwrap()] != audible
                || plugin_clock_changed
            {
                changes.push(TrackEdit {
                    index,
                    rack: rack::Update::prepare(
                        old,
                        t,
                        after,
                        rate,
                        clock.clone(),
                        plugin_clock_changed,
                    ),
                    score: (score_changed || refined)
                        .then(|| Channel::score(t, after, rate, clock.clone(), drafts)),
                    refined,
                    mix: Mix::prepare(t, rate, clock.clone(), audible, Some(old)),
                });
            }
        }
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
        let tail = tail(after, rate);
        Edit {
            strip: strip::change(&after.master_fx, rate, false, Some(&before.master_fx)),
            clock: clock.clone(),
            exact_end: None,
            end: frame(after.beats()) + tail,
            cycle: after
                .repeat
                .then(|| (frame(after.loop_start), frame(after.loop_end))),
            graph: (structural
                || before
                    .tracks
                    .iter()
                    .zip(&after.tracks)
                    .any(|(a, b)| a.routing != b.routing || a.disabled != b.disabled))
            .then(|| graph(after, rate)),
            master: db(after.master_db),
            fade: (before.master_automation != after.master_automation
                || before.master_db != after.master_db
                || before.bpm != after.bpm
                || before.tempo != after.tempo)
                .then(|| automation::Motion::master(after, clock.clone())),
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
        if engine.clock != self.clock {
            engine.position = (self
                .clock
                .seconds(engine.clock.beat(engine.position as f64 / engine.rate))
                * engine.rate)
                .round() as u64;
            std::mem::swap(&mut engine.clock, &mut self.clock);
        }
        engine.cycle = self.cycle;
        engine.end = self.end;
        if let Some(graph) = &mut self.graph {
            engine.direct = direct_mix(graph);
            std::mem::swap(&mut engine.graph, graph);
        }
        strip::install(&mut engine.strip, &mut self.strip);
        // The old curve goes back with this message to be released.
        if let Some(fade) = &mut self.fade {
            std::mem::swap(&mut engine.fade, fade);
            let level = match &mut engine.fade {
                Some(fade) => fade.live_master(engine.position, rate),
                None => [self.master],
            };
            engine.master.set(level, rate);
        }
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
            ch.bpm = engine
                .clock
                .bpm_at(engine.clock.beat(engine.position as f64 / engine.rate))
                as f32;
            ch.echo = (engine.rate * 45.
                / engine
                    .clock
                    .bpm_at(engine.clock.beat(engine.position as f64 / engine.rate)))
                as usize;
            if let Some(events) = &mut e.score {
                ch.install_score(events, engine.position, waking, e.refined);
            } else if waking {
                ch.seek(engine.position, true);
            }
            e.rack.install(ch, engine.position);
            ch.mix(&mut e.mix, rate);
        }
        engine.include_releases();
        if let Some(end) = self.exact_end {
            engine.end = end;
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
    clicks: Option<click::Plan>,
}

/// False once the renderer is gone.
fn hand_over(
    ready: Ready,
    incoming: &mut rtrb::Producer<Ready>,
    returned: &mut rtrb::Consumer<Ready>,
    renderer: &thread::Thread,
) -> bool {
    if incoming.push(ready).is_err() {
        return false;
    }
    renderer.unpark();
    while returned.pop().is_err() {
        if returned.is_abandoned() {
            return false;
        }
        audio_wait(Duration::from_micros(200));
    }
    true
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
    let position = meter.clone();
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
            loop {
                let drafting = compiler.drafts.as_ref().is_some_and(|d| !d.is_empty());
                let signal = if drafting && previous.is_some() {
                    requests.recv_timeout(drafts::POLL)
                } else {
                    requests.recv().map_err(Into::into)
                };
                if signal == Err(mpsc::RecvTimeoutError::Disconnected) {
                    break;
                }
                // A clip audition stops on the musical boundary, without the song's FX tail.
                let exact_end = |c: &Command| {
                    c.exact_end
                        .map(|b| (c.project.clock().seconds(b as f64) * rate as f64).round() as u64)
                };
                let heard = f32::from_bits(position.beat.load(Relaxed)).max(0.);
                let command = pending.lock().unwrap().take();
                let Some(mut command) = command else {
                    // No edit is waiting. Swap in whatever finished rendering.
                    let Some(old) = &previous else { continue };
                    compiler.aim(heard, &old.project);
                    if old.generation != position.generation.load(Relaxed)
                        || !compiler.due(&old.project)
                    {
                        continue;
                    }
                    let mut edit = compiler.prepare(&old.project, &old.project, rate);
                    edit.exact_end = exact_end(old);
                    let refined = Ready {
                        generation: old.generation,
                        epoch: old.epoch,
                        update: Update::Change(edit, None),
                        clicks: None,
                    };
                    if !hand_over(refined, &mut incoming, &mut returned, &render_thread) {
                        return;
                    }
                    continue;
                };
                let exact_end = exact_end(&command);
                let beat = if command.jump { command.beat } else { heard };
                let mut clicks = None;
                let update = if !command.playing {
                    compiler = Compiler::default();
                    Update::Replace(None)
                } else if let Some(old) = &previous
                    && old.generation == command.generation
                    && old.playing
                {
                    // A count-in lasts through edits, unless the playhead moves.
                    command.count = command.count.or(old.count.filter(|_| !command.jump));
                    if click::Plan::moved(&old.project, &command.project)
                        || old.count.is_some() != command.count.is_some()
                    {
                        clicks = Some(click::Plan::new(&command.project, command.count, rate));
                    }
                    Update::Change(
                        {
                            compiler.aim(beat, &command.project);
                            let mut edit = compiler.prepare(&old.project, &command.project, rate);
                            edit.exact_end = exact_end;
                            edit
                        },
                        command.jump.then_some(command.beat),
                    )
                } else {
                    clicks = Some(click::Plan::new(&command.project, command.count, rate));
                    compiler = Compiler::live(command.beat);
                    compiler.aim(command.beat, &command.project);
                    let drafts = compiler.drafts.as_mut();
                    let mut player =
                        Box::new(Renderer::prepare(&command.project, rate, true, drafts));
                    if let Some(end) = exact_end {
                        player.end = end;
                    }
                    player.seek(command.beat);
                    Update::Replace(Some(player))
                };
                let generation = command.generation;
                let epoch = command.epoch;
                previous = command.playing.then_some(command);
                let ready = Ready {
                    generation,
                    epoch,
                    update,
                    clicks,
                };
                if !hand_over(ready, &mut incoming, &mut returned, &render_thread) {
                    return;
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

mod pace;
use pace::*;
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
    #[cfg(target_os = "linux")]
    linux_timing::playback();
    #[cfg(any(windows, target_os = "macos"))]
    let mut activity = None;
    let mut renderer = None;
    let mut blend = SeekBlend::new();
    let mut click = click::Click::new(rate);
    // Frames of the count-in left before the song begins.
    let mut count = 0;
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
                if let Some(plan) = &mut job.clicks {
                    if matches!(job.update, Update::Replace(_)) {
                        count = plan.lead;
                        click.silence();
                    }
                    click.install(plan);
                }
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
                                count = 0;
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
            #[cfg(any(windows, target_os = "macos"))]
            drop(activity.take());
            // Paused time cannot create a backlog on the next transport start.
            pace = DevicePace::default();
            lead = RenderLead::new(rate);
            thread::park_timeout(Duration::from_millis(100));
            continue;
        };
        #[cfg(target_os = "macos")]
        activity.get_or_insert_with(mac_timing::PlaybackActivity::start);
        #[cfg(windows)]
        activity.get_or_insert_with(PlaybackActivity::start);
        if queued >= target {
            let start = std::time::Instant::now();
            audio_wait(Duration::from_millis(1));
            lead.observe_wait(start.elapsed(), base, lead_limit);
            continue;
        }
        lead.last = Some(std::time::Instant::now());
        let mut b = Block {
            frames: [[0.; 2]; BLOCK],
            beat: if count > 0 {
                (-(count as f64) / engine.rate * engine.clock.bpm_at(0.) / 60.) as f32
            } else {
                engine.beat()
            },
            generation,
            epoch,
            levels: Levels::default(),
            finished: false,
        };
        engine.tap = meter.scope.channel.load(Relaxed) as usize;
        let mut followed = [[0.; 2]; BLOCK];
        let mut at = [None; BLOCK];
        for ((f, tap), at) in b.frames.iter_mut().zip(&mut followed).zip(&mut at) {
            if count > 0 {
                *at = Some(-(count as i64));
                count -= 1;
                continue;
            }
            let Some(frame) = engine.next() else {
                b.finished = true;
                break;
            };
            renderer::raise(&mut b.levels.mix, frame);
            *f = frame;
            *tap = engine.tapped;
            *at = Some(engine.position as i64 - 1);
        }
        blend.apply(&mut b.frames);
        meter.scope.write(&b.frames, &followed);
        // From here on, only the speakers hear it.
        let levels = [0, 1].map(|i| f32::from_bits(meter.click[i].load(Relaxed)));
        for (f, at) in b.frames.iter_mut().zip(at) {
            if let Some(at) = at {
                click.mix(at, f, levels);
            }
        }
        b.levels.tracks = engine.peaks;
        b.levels.over = std::mem::take(&mut engine.over);
        b.levels.cut = engine.cut();
        engine.peaks.fill([0.; 2]);
        ended = b.finished;
        if output.push(b).is_err() {
            return;
        }
        pace.expected += 1;
    }
}

#[cfg(windows)]
pub(super) use priority::{AudioTask, PlaybackActivity};
#[cfg(windows)]
mod priority {
    use windows_sys::{
        Win32::{Foundation::HANDLE, System::Threading::*},
        core::w,
    };

    pub(in crate::audio) struct AudioTask(HANDLE);
    impl AudioTask {
        pub(in crate::audio) fn register() -> Self {
            let mut index = 0;
            // SAFETY: The static task name is NUL-terminated. The OS writes
            // the task index synchronously and may decline registration.
            Self(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) })
        }
        /// For the device's own thread. Windows undoes it when the thread ends.
        pub(in crate::audio) fn pin() {
            std::mem::forget(Self::register());
        }
    }
    /// Playback keeps its speed when other programs want the whole computer,
    /// and when the window is hidden. Lasts from play to stop.
    pub(in crate::audio) struct PlaybackActivity(PROCESS_CREATION_FLAGS);
    impl PlaybackActivity {
        pub(in crate::audio) fn start() -> Self {
            throttle(false);
            // SAFETY: The pseudo handle always means this process.
            unsafe {
                let me = GetCurrentProcess();
                let old = GetPriorityClass(me);
                if old == NORMAL_PRIORITY_CLASS {
                    SetPriorityClass(me, ABOVE_NORMAL_PRIORITY_CLASS);
                }
                Self(old)
            }
        }
    }
    impl Drop for PlaybackActivity {
        fn drop(&mut self) {
            if self.0 == NORMAL_PRIORITY_CLASS {
                // SAFETY: As above.
                unsafe { SetPriorityClass(GetCurrentProcess(), self.0) };
            }
            throttle(true);
        }
    }
    /// Whether Windows may slow the process and its timers to save power.
    fn throttle(allowed: bool) {
        let both = PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION;
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: if allowed { 0 } else { both },
            StateMask: 0,
        };
        // SAFETY: The struct and its size agree. Older systems decline.
        unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of_val(&state) as u32,
            );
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

#[test]
fn live_preview_tracks_seeks_and_yields_to_the_full_render() {
    let mut song = Project::default();
    let frames = (0..48000 * 6)
        .map(|i| [(TAU * 220. * i as f32 / 48000.).sin() * 0.4; 2])
        .collect();
    song.samples.push(Sample::transient(frames, 48000));
    let mut t = Track::new("audio", Sound::Audio);
    let mut c = Clip::new("recording", 0., 10.);
    c.sample = Some(0);
    t.clips.push(c);
    song.tracks.push(t);
    let old = song.clone();
    let mut live = Renderer::new(&old, 48000, true);
    live.seek(2.);
    song.tracks[0].clips[0].time.pitch = 4.;
    let mut compiler = Compiler::live(2.);
    compiler.prepare(&old, &song, 48000).apply(&mut live);
    let check = |r: &mut Renderer| {
        let peak = (0..2048)
            .map(|_| r.next().unwrap()[0].abs())
            .skip(512)
            .fold(0f32, f32::max);
        assert!(peak > 0.01);
    };
    check(&mut live);
    compiler.aim(7., &song);
    compiler.prepare(&song, &song, 48000).apply(&mut live);
    live.seek(7.);
    check(&mut live);
    let exact =
        crate::dsp::stretch::prepared(&song.samples[0], &song.tracks[0].clips[0], &song.clock());
    compiler.aim(live.beat(), &song);
    compiler.prepare(&song, &song, 48000).apply(&mut live);
    let recording = live.tracks[0].1.events[0].recording.as_ref().unwrap();
    assert!(recording.windows.is_none());
    assert!(Arc::ptr_eq(&recording.sample, &exact.sample));
    assert!(!compiler.due(&song));
    check(&mut live);
}
